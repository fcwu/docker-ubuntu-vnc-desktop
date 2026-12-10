//! Opus packets out of the Ogg stream ffmpeg writes (RFC 7845).

/// Collects Ogg bytes and hands out Opus audio packets, skipping the
/// `OpusHead` and `OpusTags` header packets.
#[derive(Default)]
pub struct OpusReader {
    buf: Vec<u8>,
    partial: Vec<u8>,
    packets_seen: u64,
}

impl OpusReader {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        loop {
            match self.buf.windows(4).position(|w| w == b"OggS") {
                Some(0) => {}
                Some(n) => {
                    self.buf.drain(..n);
                }
                None => {
                    let keep = self.buf.len().min(3);
                    self.buf.drain(..self.buf.len() - keep);
                    return out;
                }
            }
            if self.buf.len() < 27 {
                return out;
            }
            let segments = usize::from(self.buf[26]);
            let header = 27 + segments;
            if self.buf.len() < header {
                return out;
            }
            let lacing: Vec<usize> = self.buf[27..header]
                .iter()
                .map(|&b| usize::from(b))
                .collect();
            let body: usize = lacing.iter().sum();
            if self.buf.len() < header + body {
                return out;
            }
            let page: Vec<u8> = self.buf.drain(..header + body).skip(header).collect();
            let mut pos = 0;
            for l in lacing {
                self.partial.extend_from_slice(&page[pos..pos + l]);
                pos += l;
                if l < 255 {
                    let packet = std::mem::take(&mut self.partial);
                    self.packets_seen += 1;
                    if self.packets_seen > 2 {
                        out.push(packet);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// One Ogg page holding `packets`; the last one continues on the next
    /// page when `open` is set.
    pub fn page(packets: &[&[u8]], open: bool, continued: bool) -> Vec<u8> {
        let mut lacing = Vec::new();
        for (i, p) in packets.iter().enumerate() {
            let mut n = p.len();
            if open && i == packets.len() - 1 {
                assert_eq!(n % 255, 0, "an open packet fills whole segments");
            }
            while n >= 255 {
                lacing.push(255u8);
                n -= 255;
            }
            if !(open && i == packets.len() - 1) {
                lacing.push(n as u8);
            }
        }
        let mut v = b"OggS".to_vec();
        v.push(0);
        v.push(if continued { 1 } else { 0 });
        v.extend([0u8; 8]); // granule
        v.extend([1, 0, 0, 0]); // serial
        v.extend([0u8; 4]); // sequence
        v.extend([0u8; 4]); // CRC, not checked
        v.push(lacing.len() as u8);
        v.extend(&lacing);
        for p in packets {
            v.extend(*p);
        }
        v
    }

    #[test]
    fn skips_headers() {
        let mut r = OpusReader::default();
        let mut s = page(&[b"OpusHead........"], false, false);
        s.extend(page(&[b"OpusTags...."], false, false));
        s.extend(page(&[b"aa", b"bbb"], false, false));
        assert_eq!(r.push(&s), vec![b"aa".to_vec(), b"bbb".to_vec()]);
    }

    #[test]
    fn pages_split_across_reads() {
        let mut s = page(&[b"OpusHead"], false, false);
        s.extend(page(&[b"OpusTags"], false, false));
        s.extend(page(&[b"one", b"two"], false, false));
        let mut r = OpusReader::default();
        let mut out = Vec::new();
        for c in s.chunks(5) {
            out.extend(r.push(c));
        }
        assert_eq!(out, vec![b"one".to_vec(), b"two".to_vec()]);
    }

    #[test]
    fn long_and_continued_packets() {
        let big = vec![7u8; 600];
        let mut s = page(&[b"OpusHead"], false, false);
        s.extend(page(&[b"OpusTags"], false, false));
        s.extend(page(&[&big[..255]], true, false));
        s.extend(page(&[&big[255..], b"x"], false, true));
        let mut r = OpusReader::default();
        assert_eq!(r.push(&s), vec![big, b"x".to_vec()]);
    }

    #[test]
    fn garbage_is_skipped_until_a_page() {
        let mut s = b"junk".to_vec();
        s.extend(page(&[b"OpusHead"], false, false));
        s.extend(page(&[b"OpusTags"], false, false));
        s.extend(page(&[b"z"], false, false));
        assert_eq!(OpusReader::default().push(&s), vec![b"z".to_vec()]);
    }
}
