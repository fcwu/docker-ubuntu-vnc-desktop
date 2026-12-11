//! Pixel formats and the Raw and ZRLE encodings of RFB.

use anyhow::{Result, bail};
use flate2::{Compress, Compression, FlushCompress};

use crate::gnome::screen::Rect;
use crate::webrtc::capture::Frame;

pub const ENC_RAW: i32 = 0;
pub const ENC_ZRLE: i32 = 16;
const ZRLE_TILE: u32 = 64;

/// An RFB pixel format; only true colour is supported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelFormat {
    pub bpp: u8,
    pub depth: u8,
    pub big_endian: bool,
    pub true_colour: bool,
    pub red_max: u16,
    pub green_max: u16,
    pub blue_max: u16,
    pub red_shift: u8,
    pub green_shift: u8,
    pub blue_shift: u8,
}

impl PixelFormat {
    /// What the server offers: 32 bits, little endian, `0x00RRGGBB`, the
    /// layout of GStreamer's BGRx.
    pub const SERVER: Self = Self {
        bpp: 32,
        depth: 24,
        big_endian: false,
        true_colour: true,
        red_max: 255,
        green_max: 255,
        blue_max: 255,
        red_shift: 16,
        green_shift: 8,
        blue_shift: 0,
    };

    pub fn to_bytes(self) -> [u8; 16] {
        let mut b = [0u8; 16];
        b[0] = self.bpp;
        b[1] = self.depth;
        b[2] = self.big_endian as u8;
        b[3] = self.true_colour as u8;
        b[4..6].copy_from_slice(&self.red_max.to_be_bytes());
        b[6..8].copy_from_slice(&self.green_max.to_be_bytes());
        b[8..10].copy_from_slice(&self.blue_max.to_be_bytes());
        b[10] = self.red_shift;
        b[11] = self.green_shift;
        b[12] = self.blue_shift;
        b
    }

    pub fn from_bytes(b: &[u8; 16]) -> Result<Self> {
        let f = Self {
            bpp: b[0],
            depth: b[1],
            big_endian: b[2] != 0,
            true_colour: b[3] != 0,
            red_max: u16::from_be_bytes([b[4], b[5]]),
            green_max: u16::from_be_bytes([b[6], b[7]]),
            blue_max: u16::from_be_bytes([b[8], b[9]]),
            red_shift: b[10],
            green_shift: b[11],
            blue_shift: b[12],
        };
        if !f.true_colour {
            bail!("colour map pixel formats are not supported");
        }
        if !matches!(f.bpp, 8 | 16 | 32) {
            bail!("{} bits per pixel is not supported", f.bpp);
        }
        Ok(f)
    }

    fn bytes(self) -> usize {
        usize::from(self.bpp / 8)
    }

    fn pixel(self, r: u8, g: u8, b: u8) -> u32 {
        let scale = |v: u8, max: u16| (u32::from(v) * u32::from(max) + 127) / 255;
        scale(r, self.red_max) << self.red_shift
            | scale(g, self.green_max) << self.green_shift
            | scale(b, self.blue_max) << self.blue_shift
    }

    fn put(self, out: &mut Vec<u8>, p: u32, n: usize) {
        let b = p.to_le_bytes();
        let be = p.to_be_bytes();
        match (n, self.big_endian) {
            (_, false) => out.extend_from_slice(&b[..n]),
            (_, true) => out.extend_from_slice(&be[4 - n..]),
        }
    }

    /// Bytes of a compressed pixel in ZRLE, and which of the pixel's bytes
    /// they are: 3 when every colour bit fits in 3 of the 4 bytes.
    fn cpixel(self) -> (usize, usize) {
        if self.bpp != 32 || self.depth > 24 {
            return (self.bytes(), 0);
        }
        let mask = u32::from(self.red_max) << self.red_shift
            | u32::from(self.green_max) << self.green_shift
            | u32::from(self.blue_max) << self.blue_shift;
        // Offset into the bytes as `put` writes them.
        match (mask & 0xff00_0000 == 0, mask & 0xff == 0, self.big_endian) {
            (true, _, false) => (3, 0),
            (true, _, true) => (3, 1),
            (_, true, false) => (3, 1),
            (_, true, true) => (3, 0),
            _ => (4, 0),
        }
    }
}

/// Pixels of `r` in `f` (BGRx), converted to `pf`.
fn pixels(f: &Frame, r: Rect, pf: PixelFormat) -> Vec<u32> {
    let mut v = Vec::with_capacity((r.w * r.h) as usize);
    let stride = f.width as usize * 4;
    for y in r.y..r.y + r.h {
        let row = &f.data[y as usize * stride..][..stride];
        for x in r.x..r.x + r.w {
            let p = &row[x as usize * 4..][..4];
            v.push(pf.pixel(p[2], p[1], p[0]));
        }
    }
    v
}

fn put_cpixel(out: &mut Vec<u8>, pf: PixelFormat, p: u32, n: usize, skip: usize) {
    let mut full = Vec::with_capacity(4);
    pf.put(&mut full, p, pf.bytes());
    out.extend_from_slice(&full[skip..skip + n]);
}

/// Raw encoding of `r`.
pub fn raw(f: &Frame, r: Rect, pf: PixelFormat) -> Vec<u8> {
    let n = pf.bytes();
    let mut out = Vec::with_capacity((r.w * r.h) as usize * n);
    if pf == PixelFormat::SERVER {
        let stride = f.width as usize * 4;
        for y in r.y..r.y + r.h {
            let a = y as usize * stride + r.x as usize * 4;
            out.extend_from_slice(&f.data[a..a + r.w as usize * 4]);
        }
        return out;
    }
    for p in pixels(f, r, pf) {
        pf.put(&mut out, p, n);
    }
    out
}

/// One connection's ZRLE state: the zlib stream lasts as long as the
/// connection.
pub struct Zrle {
    z: Compress,
}

impl Default for Zrle {
    fn default() -> Self {
        Self {
            z: Compress::new(Compression::new(3), true),
        }
    }
}

impl Zrle {
    /// ZRLE data of `r`: a length and the compressed tiles.
    pub fn encode(&mut self, f: &Frame, r: Rect, pf: PixelFormat) -> Result<Vec<u8>> {
        let tiles = tiles(f, r, pf);
        let mut z = Vec::with_capacity(tiles.len() / 2 + 64);
        let start_in = self.z.total_in();
        loop {
            let consumed = (self.z.total_in() - start_in) as usize;
            z.reserve(tiles.len() / 2 + 1024);
            self.z
                .compress_vec(&tiles[consumed..], &mut z, FlushCompress::Sync)?;
            let consumed = (self.z.total_in() - start_in) as usize;
            if consumed == tiles.len() && z.len() < z.capacity() {
                break;
            }
        }
        let mut out = Vec::with_capacity(z.len() + 4);
        out.extend_from_slice(&(z.len() as u32).to_be_bytes());
        out.extend_from_slice(&z);
        Ok(out)
    }
}

/// The uncompressed ZRLE tiles of `r`: solid, packed palette or raw.
pub fn tiles(f: &Frame, r: Rect, pf: PixelFormat) -> Vec<u8> {
    let (n, skip) = pf.cpixel();
    let mut out = Vec::new();
    let mut ty = r.y;
    while ty < r.y + r.h {
        let th = ZRLE_TILE.min(r.y + r.h - ty);
        let mut tx = r.x;
        while tx < r.x + r.w {
            let tw = ZRLE_TILE.min(r.x + r.w - tx);
            let t = Rect {
                x: tx,
                y: ty,
                w: tw,
                h: th,
            };
            let px = pixels(f, t, pf);
            let mut palette: Vec<u32> = Vec::with_capacity(16);
            for &p in &px {
                if !palette.contains(&p) {
                    if palette.len() == 16 {
                        palette.clear();
                        break;
                    }
                    palette.push(p);
                }
            }
            match palette.len() {
                1 => {
                    out.push(1);
                    put_cpixel(&mut out, pf, palette[0], n, skip);
                }
                2..=16 => {
                    out.push(palette.len() as u8);
                    for &p in &palette {
                        put_cpixel(&mut out, pf, p, n, skip);
                    }
                    let bits = match palette.len() {
                        2 => 1,
                        3..=4 => 2,
                        _ => 4,
                    };
                    for row in px.chunks(tw as usize) {
                        let mut byte = 0u8;
                        let mut used = 0;
                        for p in row {
                            let i = palette.iter().position(|q| q == p).unwrap() as u8;
                            byte = byte << bits | i;
                            used += bits;
                            if used == 8 {
                                out.push(byte);
                                byte = 0;
                                used = 0;
                            }
                        }
                        if used > 0 {
                            out.push(byte << (8 - used));
                        }
                    }
                }
                _ => {
                    out.push(0);
                    for p in px {
                        put_cpixel(&mut out, pf, p, n, skip);
                    }
                }
            }
            tx += tw;
        }
        ty += th;
    }
    out
}

/// Join tiles that touch in the same row of tiles, so a wide change is one
/// rectangle.
pub fn merge_rows(rects: Vec<Rect>) -> Vec<Rect> {
    let mut out: Vec<Rect> = Vec::with_capacity(rects.len());
    for r in rects {
        match out.last_mut() {
            Some(l) if l.y == r.y && l.h == r.h && l.x + l.w == r.x => l.w += r.w,
            _ => out.push(r),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Decompress, FlushDecompress};

    /// noVNC's pixel format: 32 bits, little endian, R in the low byte.
    pub const NOVNC: PixelFormat = PixelFormat {
        bpp: 32,
        depth: 24,
        big_endian: false,
        true_colour: true,
        red_max: 255,
        green_max: 255,
        blue_max: 255,
        red_shift: 0,
        green_shift: 8,
        blue_shift: 16,
    };

    /// A frame where pixel (x, y) has red x, green y and blue 7.
    fn gradient(w: u32, h: u32) -> Frame {
        let mut data = Vec::new();
        for y in 0..h {
            for x in 0..w {
                data.extend_from_slice(&[7, y as u8, x as u8, 0]);
            }
        }
        Frame {
            width: w,
            height: h,
            pix_fmt: "bgr0",
            data,
        }
    }

    fn full(f: &Frame) -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: f.width,
            h: f.height,
        }
    }

    #[test]
    fn pixel_format_round_trip() {
        let b = NOVNC.to_bytes();
        assert_eq!(PixelFormat::from_bytes(&b).unwrap(), NOVNC);
        let mut cmap = b;
        cmap[3] = 0;
        assert!(PixelFormat::from_bytes(&cmap).is_err());
    }

    #[test]
    fn raw_in_server_and_client_formats() {
        let f = gradient(3, 2);
        let r = Rect {
            x: 1,
            y: 1,
            w: 2,
            h: 1,
        };
        assert_eq!(raw(&f, r, PixelFormat::SERVER), [7, 1, 1, 0, 7, 1, 2, 0]);
        assert_eq!(raw(&f, r, NOVNC), [1, 1, 7, 0, 2, 1, 7, 0]);
        let rgb565 = PixelFormat {
            bpp: 16,
            depth: 16,
            big_endian: true,
            red_max: 31,
            green_max: 63,
            blue_max: 31,
            red_shift: 11,
            green_shift: 5,
            blue_shift: 0,
            ..NOVNC
        };
        let white = Frame {
            width: 1,
            height: 1,
            pix_fmt: "bgr0",
            data: vec![255, 255, 255, 0],
        };
        assert_eq!(raw(&white, full(&white), rgb565), [0xff, 0xff]);
    }

    /// Decode ZRLE tiles of a rectangle with 3-byte pixels back to pixels.
    fn decode(data: &[u8], r: Rect) -> Vec<[u8; 3]> {
        let mut out = vec![[0u8; 3]; (r.w * r.h) as usize];
        let mut i = 0;
        let mut ty = 0;
        while ty < r.h {
            let th = 64.min(r.h - ty);
            let mut tx = 0;
            while tx < r.w {
                let tw = 64.min(r.w - tx);
                let sub = data[i];
                i += 1;
                let mut set = |x: u32, y: u32, p: [u8; 3]| {
                    out[((ty + y) * r.w + tx + x) as usize] = p;
                };
                let read = |i: &mut usize| {
                    let p = [data[*i], data[*i + 1], data[*i + 2]];
                    *i += 3;
                    p
                };
                match sub {
                    0 => {
                        for y in 0..th {
                            for x in 0..tw {
                                let p = read(&mut i);
                                set(x, y, p);
                            }
                        }
                    }
                    1 => {
                        let p = read(&mut i);
                        for y in 0..th {
                            for x in 0..tw {
                                set(x, y, p);
                            }
                        }
                    }
                    n @ 2..=16 => {
                        let pal: Vec<[u8; 3]> = (0..n).map(|_| read(&mut i)).collect();
                        let bits = if n == 2 {
                            1
                        } else if n <= 4 {
                            2
                        } else {
                            4
                        };
                        for y in 0..th {
                            let mut used = 8;
                            let mut byte = 0u8;
                            for x in 0..tw {
                                if used == 8 {
                                    byte = data[i];
                                    i += 1;
                                    used = 0;
                                }
                                let idx = (byte >> (8 - bits - used)) & ((1 << bits) - 1);
                                used += bits;
                                set(x, y, pal[idx as usize]);
                            }
                        }
                    }
                    s => panic!("subencoding {s}"),
                }
                tx += tw;
            }
            ty += th;
        }
        out
    }

    #[test]
    fn zrle_decodes_back_to_the_frame() {
        let f = gradient(150, 70);
        let r = full(&f);
        let mut z = Zrle::default();
        // Twice, so the second rectangle depends on the persistent stream.
        let mut inflate = Decompress::new(true);
        for _ in 0..2 {
            let enc = z.encode(&f, r, NOVNC).unwrap();
            let len = u32::from_be_bytes(enc[..4].try_into().unwrap()) as usize;
            assert_eq!(len, enc.len() - 4);
            let mut plain = Vec::with_capacity(1 << 20);
            inflate
                .decompress_vec(&enc[4..], &mut plain, FlushDecompress::Sync)
                .unwrap();
            let px = decode(&plain, r);
            for (i, p) in px.iter().enumerate() {
                let (x, y) = (i as u32 % r.w, i as u32 / r.w);
                assert_eq!(*p, [x as u8, y as u8, 7], "pixel {x},{y}");
            }
        }
    }

    #[test]
    fn zrle_solid_and_palette_tiles() {
        let mut f = gradient(64, 2);
        f.data.iter_mut().for_each(|b| *b = 9);
        let t = tiles(&f, full(&f), NOVNC);
        assert_eq!(t, [1, 9, 9, 9]);
        // Two colours: one bit per pixel, rows padded to bytes.
        let mut g = gradient(3, 2);
        g.data = [[0, 0, 0, 0], [255, 255, 255, 0]].repeat(3).concat();
        let t = tiles(&g, full(&g), NOVNC);
        assert_eq!(t, [2, 0, 0, 0, 255, 255, 255, 0b0100_0000, 0b1010_0000]);
        assert_eq!(decode(&t, full(&g))[1], [255, 255, 255]);
    }

    #[test]
    fn cpixel_bytes() {
        assert_eq!(NOVNC.cpixel(), (3, 0));
        assert_eq!(PixelFormat::SERVER.cpixel(), (3, 0));
        let high = PixelFormat {
            red_shift: 24,
            green_shift: 16,
            blue_shift: 8,
            ..NOVNC
        };
        assert_eq!(high.cpixel(), (3, 1));
        let sixteen = PixelFormat {
            bpp: 16,
            depth: 16,
            ..NOVNC
        };
        assert_eq!(sixteen.cpixel(), (2, 0));
    }

    #[test]
    fn merges_neighbours_in_a_row() {
        let r = |x, y| Rect { x, y, w: 64, h: 64 };
        assert_eq!(
            merge_rows(vec![r(0, 0), r(64, 0), r(192, 0), r(0, 64)]),
            [
                Rect {
                    x: 0,
                    y: 0,
                    w: 128,
                    h: 64
                },
                r(192, 0),
                r(0, 64)
            ]
        );
    }
}
