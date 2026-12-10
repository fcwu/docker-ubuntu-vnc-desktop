//! A VNC server (RFB 3.8) for GNOME on Wayland, which has none of its own
//! besides RDP.
//!
//! The picture comes from the screen cast in [`Gnome`]; updates carry the
//! 64x64 tiles that changed since the client's last update. Keys and the
//! pointer go to Mutter's remote desktop session. Clipboard text goes both
//! ways: Latin-1 cut text, and UTF-8 with the Extended Clipboard extension.

pub mod encode;

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

use crate::clipboard::{ClipboardHub, MAX_TEXT_BYTES, Origin};
use crate::gnome::Gnome;
use crate::gnome::mutter::{AXIS_HORIZONTAL, AXIS_VERTICAL, BTN_LEFT, BTN_MIDDLE, BTN_RIGHT};
use crate::gnome::screen::{Rect, changed_tiles};
use encode::{ENC_RAW, ENC_ZRLE, PixelFormat, Zrle, merge_rows};

pub const ENC_DESKTOP_SIZE: i32 = -223;
pub const ENC_EXT_DESKTOP_SIZE: i32 = -308;
pub const ENC_EXT_CLIPBOARD: i32 = 0xC0A1_E5CE_u32 as i32;

const SEC_NONE: u8 = 1;
const SEC_VNC: u8 = 2;

const CLIP_TEXT: u32 = 1;
const CLIP_CAPS: u32 = 1 << 24;
const CLIP_REQUEST: u32 = 1 << 25;
const CLIP_PEEK: u32 = 1 << 26;
const CLIP_NOTIFY: u32 = 1 << 27;
const CLIP_PROVIDE: u32 = 1 << 28;

const NAME: &str = "GNOME";
/// Longest a client message may be, apart from cut text.
const MAX_CUT: usize = 16 << 20;
const FIRST_FRAME: Duration = Duration::from_secs(10);

pub struct Server {
    pub gnome: Arc<Gnome>,
    pub password: Option<String>,
    pub hub: Arc<ClipboardHub>,
}

/// Accept VNC clients for the life of the process.
pub fn spawn(listener: TcpListener, server: Arc<Server>) {
    tokio::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((stream, peer)) => {
                    let srv = server.clone();
                    tokio::spawn(async move {
                        let _ = stream.set_nodelay(true);
                        let (r, w) = stream.into_split();
                        match srv.client(r, w).await {
                            Ok(()) => debug!("vnc: {peer} disconnected"),
                            Err(e) => info!("vnc: {peer}: {e:#}"),
                        }
                    });
                }
                Err(e) => {
                    warn!("vnc: accept failed: {e}");
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }
        }
    });
}

/// Messages from the client the writer acts on.
#[derive(Debug, PartialEq)]
enum Msg {
    PixelFormat(PixelFormat),
    Encodings(Vec<i32>),
    Update { incremental: bool, rect: Rect },
    Cut(String),
    ExtCut { flags: u32, payload: Vec<u8> },
    SetDesktopSize,
}

/// The response to a VNC authentication challenge: the challenge encrypted
/// with DES under the password, with the bits of each key byte reversed.
pub fn vnc_response(password: &str, challenge: &[u8; 16]) -> [u8; 16] {
    use des::cipher::{BlockEncrypt, KeyInit, generic_array::GenericArray};
    let mut key = [0u8; 8];
    for (k, b) in key.iter_mut().zip(password.bytes()) {
        *k = b.reverse_bits();
    }
    let cipher = des::Des::new(GenericArray::from_slice(&key));
    let mut out = *challenge;
    for block in out.chunks_mut(8) {
        cipher.encrypt_block(GenericArray::from_mut_slice(block));
    }
    out
}

fn random16() -> Result<[u8; 16]> {
    use std::io::Read;
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b)
}

/// Minor version of a client's `RFB 003.00x` greeting: 3, 7 or 8.
fn client_version(v: &[u8; 12]) -> Result<u32> {
    let s = std::str::from_utf8(v).context("bad protocol version")?;
    let minor: u32 = s
        .strip_prefix("RFB 003.")
        .and_then(|r| r.trim_end().parse().ok())
        .with_context(|| format!("bad protocol version {s:?}"))?;
    Ok(match minor {
        7 => 7,
        8.. => 8,
        _ => 3,
    })
}

async fn read_u8(r: &mut (impl AsyncRead + Unpin)) -> Result<u8> {
    Ok(r.read_u8().await?)
}

async fn skip(r: &mut (impl AsyncRead + Unpin), n: usize) -> Result<()> {
    let mut b = vec![0u8; n];
    r.read_exact(&mut b).await?;
    Ok(())
}

/// One client message; `None` for messages that need no answer.
async fn read_msg(r: &mut (impl AsyncRead + Unpin)) -> Result<Option<Msg>> {
    let t = read_u8(r).await?;
    Ok(match t {
        0 => {
            skip(r, 3).await?;
            let mut b = [0u8; 16];
            r.read_exact(&mut b).await?;
            Some(Msg::PixelFormat(PixelFormat::from_bytes(&b)?))
        }
        2 => {
            skip(r, 1).await?;
            let n = r.read_u16().await?;
            let mut v = Vec::with_capacity(n.into());
            for _ in 0..n {
                v.push(r.read_i32().await?);
            }
            Some(Msg::Encodings(v))
        }
        3 => {
            let incremental = read_u8(r).await? != 0;
            let rect = Rect {
                x: r.read_u16().await?.into(),
                y: r.read_u16().await?.into(),
                w: r.read_u16().await?.into(),
                h: r.read_u16().await?.into(),
            };
            Some(Msg::Update { incremental, rect })
        }
        6 => {
            skip(r, 3).await?;
            let len = r.read_i32().await?;
            let n = len.unsigned_abs() as usize;
            if n > MAX_CUT {
                bail!("cut text of {n} bytes is too long");
            }
            let mut b = vec![0u8; n];
            r.read_exact(&mut b).await?;
            if len >= 0 {
                Some(Msg::Cut(b.iter().map(|&c| char::from(c)).collect()))
            } else if n >= 4 {
                let flags = u32::from_be_bytes(b[..4].try_into().unwrap());
                Some(Msg::ExtCut {
                    flags,
                    payload: b[4..].to_vec(),
                })
            } else {
                None
            }
        }
        251 => {
            skip(r, 5).await?;
            let screens = read_u8(r).await?;
            skip(r, 1 + 16 * usize::from(screens)).await?;
            Some(Msg::SetDesktopSize)
        }
        _ => bail!("unknown message type {t}"),
    })
}

/// Key and pointer input of one client; mouse buttons are diffed against
/// the previous pointer event.
#[derive(Default)]
struct Input {
    mask: u8,
    pos: Option<(u16, u16)>,
}

/// Mutter calls for an RFB pointer event: motion when the position moved,
/// then button changes; wheel buttons 4-7 scroll one step when pressed.
#[derive(Debug, PartialEq)]
enum PointerCall {
    Motion(u16, u16),
    Button(i32, bool),
    Axis(u32, i32),
}

impl Input {
    fn pointer(&mut self, mask: u8, x: u16, y: u16) -> Vec<PointerCall> {
        let mut out = Vec::new();
        if self.pos != Some((x, y)) {
            out.push(PointerCall::Motion(x, y));
            self.pos = Some((x, y));
        }
        let changed = mask ^ self.mask;
        for (bit, code) in [(0, BTN_LEFT), (1, BTN_MIDDLE), (2, BTN_RIGHT)] {
            if changed & (1 << bit) != 0 {
                out.push(PointerCall::Button(code, mask & (1 << bit) != 0));
            }
        }
        for (bit, axis, steps) in [
            (3, AXIS_VERTICAL, -1),
            (4, AXIS_VERTICAL, 1),
            (5, AXIS_HORIZONTAL, -1),
            (6, AXIS_HORIZONTAL, 1),
        ] {
            if changed & mask & (1 << bit) != 0 {
                out.push(PointerCall::Axis(axis, steps));
            }
        }
        self.mask = mask;
        out
    }
}

/// What the writer knows about the client.
struct Client {
    id: u64,
    pf: PixelFormat,
    zrle: bool,
    desktop_size: bool,
    ext_desktop_size: bool,
    ext_clipboard: bool,
    pending: Option<(bool, Rect)>,
    last: Option<Arc<crate::webrtc::capture::Frame>>,
    last_seq: u64,
    size: (u32, u32),
    z: Zrle,
}

impl Server {
    async fn client(
        &self,
        mut r: impl AsyncRead + Unpin + Send + 'static,
        mut w: impl AsyncWrite + Unpin,
    ) -> Result<()> {
        w.write_all(b"RFB 003.008\n").await?;
        let mut v = [0u8; 12];
        r.read_exact(&mut v).await?;
        let minor = client_version(&v)?;
        self.security(&mut r, &mut w, minor).await?;
        let _shared = read_u8(&mut r).await?;

        let screen = self.gnome.screen.clone();
        let (seq, frame) = match screen.latest() {
            Some(f) => f,
            None => tokio::task::spawn_blocking(move || {
                screen.wait_after(0, Instant::now() + FIRST_FRAME)
            })
            .await?
            .context("GNOME Shell shows no screen yet")?,
        };
        let size = (frame.width, frame.height);
        let mut init = Vec::with_capacity(24 + NAME.len());
        init.extend_from_slice(&(size.0 as u16).to_be_bytes());
        init.extend_from_slice(&(size.1 as u16).to_be_bytes());
        init.extend_from_slice(&PixelFormat::SERVER.to_bytes());
        init.extend_from_slice(&(NAME.len() as u32).to_be_bytes());
        init.extend_from_slice(NAME.as_bytes());
        w.write_all(&init).await?;

        let (tx, rx) = mpsc::channel(64);
        let gnome = self.gnome.clone();
        let reader = tokio::spawn(async move {
            let mut input = Input::default();
            loop {
                let t = r.read_u8().await?;
                match t {
                    4 => {
                        let down = read_u8(&mut r).await? != 0;
                        skip(&mut r, 2).await?;
                        let sym = r.read_u32().await?;
                        if let Err(e) = gnome.key(sym, down).await {
                            debug!("vnc: key {sym:#x}: {e:#}");
                        }
                    }
                    5 => {
                        let mask = read_u8(&mut r).await?;
                        let (x, y) = (r.read_u16().await?, r.read_u16().await?);
                        for call in input.pointer(mask, x, y) {
                            let res = match call {
                                PointerCall::Motion(x, y) => {
                                    gnome.motion(f64::from(x), f64::from(y)).await
                                }
                                PointerCall::Button(b, d) => gnome.button(b, d).await,
                                PointerCall::Axis(a, s) => gnome.axis(a, s).await,
                            };
                            if let Err(e) = res {
                                debug!("vnc: pointer: {e:#}");
                            }
                        }
                    }
                    _ => {
                        let mut prefixed = std::io::Cursor::new([t]).chain(&mut r);
                        if let Some(m) = read_msg(&mut prefixed).await?
                            && tx.send(m).await.is_err()
                        {
                            return anyhow::Ok(());
                        }
                    }
                }
            }
        });

        let mut c = Client {
            id: self.hub.new_client(),
            pf: PixelFormat::SERVER,
            zrle: false,
            desktop_size: false,
            ext_desktop_size: false,
            ext_clipboard: false,
            pending: None,
            last: None,
            last_seq: seq,
            size,
            z: Zrle::default(),
        };
        let result = self.serve(&mut w, rx, &mut c).await;
        reader.abort();
        match reader.await {
            Ok(Err(e)) => Err(e),
            _ => result,
        }
    }

    async fn security(
        &self,
        r: &mut (impl AsyncRead + Unpin),
        w: &mut (impl AsyncWrite + Unpin),
        minor: u32,
    ) -> Result<()> {
        let kind = if self.password.is_some() {
            SEC_VNC
        } else {
            SEC_NONE
        };
        if minor >= 7 {
            w.write_all(&[1, kind]).await?;
            let chosen = read_u8(r).await?;
            if chosen != kind {
                bail!("client chose security type {chosen}, offered {kind}");
            }
        } else {
            w.write_u32(kind.into()).await?;
        }
        let ok = match &self.password {
            None => true,
            Some(p) => {
                let challenge = random16()?;
                w.write_all(&challenge).await?;
                let mut resp = [0u8; 16];
                r.read_exact(&mut resp).await?;
                use subtle::ConstantTimeEq;
                bool::from(vnc_response(p, &challenge).ct_eq(&resp))
            }
        };
        if ok {
            if minor >= 8 || kind == SEC_VNC {
                w.write_u32(0).await?;
            }
            return Ok(());
        }
        w.write_u32(1).await?;
        if minor >= 8 {
            let reason = b"Authentication failed";
            w.write_u32(reason.len() as u32).await?;
            w.write_all(reason).await?;
        }
        bail!("wrong VNC password")
    }

    async fn serve(
        &self,
        w: &mut (impl AsyncWrite + Unpin),
        mut rx: mpsc::Receiver<Msg>,
        c: &mut Client,
    ) -> Result<()> {
        let mut frames = self.gnome.screen.subscribe();
        let mut clip = self.hub.subscribe();
        loop {
            if c.pending.is_some() {
                self.update(w, c).await?;
            }
            tokio::select! {
                m = rx.recv() => match m {
                    None => return Ok(()),
                    Some(m) => self.handle(w, c, m).await?,
                },
                changed = frames.changed() => changed?,
                change = clip.recv() => match change {
                    Ok(ch) if ch.origin != Origin::Browser(c.id) => self.offer_clipboard(w, c, &ch.text).await?,
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(e) => return Err(e.into()),
                },
            }
        }
    }

    async fn handle(
        &self,
        w: &mut (impl AsyncWrite + Unpin),
        c: &mut Client,
        m: Msg,
    ) -> Result<()> {
        match m {
            Msg::PixelFormat(pf) => {
                c.pf = pf;
                c.last = None;
            }
            Msg::Encodings(e) => {
                c.zrle = e.contains(&ENC_ZRLE);
                c.desktop_size = e.contains(&ENC_DESKTOP_SIZE);
                c.ext_desktop_size = e.contains(&ENC_EXT_DESKTOP_SIZE);
                let ext = e.contains(&ENC_EXT_CLIPBOARD);
                if ext && !c.ext_clipboard {
                    let mut caps = Vec::new();
                    caps.extend_from_slice(
                        &(CLIP_CAPS
                            | CLIP_REQUEST
                            | CLIP_PEEK
                            | CLIP_NOTIFY
                            | CLIP_PROVIDE
                            | CLIP_TEXT)
                            .to_be_bytes(),
                    );
                    caps.extend_from_slice(&(MAX_TEXT_BYTES as u32).to_be_bytes());
                    ext_cut(w, &caps).await?;
                }
                c.ext_clipboard = ext;
            }
            Msg::Update { incremental, rect } => {
                // A full request wins over incremental ones.
                let full = c.pending.is_some_and(|(inc, _)| !inc);
                c.pending = Some((incremental && !full, rect));
            }
            Msg::Cut(text) => {
                self.hub.set(&text, Origin::Browser(c.id));
            }
            Msg::ExtCut { flags, payload } => self.ext_clipboard(w, c, flags, &payload).await?,
            Msg::SetDesktopSize => {
                // Only vncd changes the size; tell the client it may not.
                if c.ext_desktop_size {
                    let mut rect = rect_header(1, 3, c.size.0, c.size.1, ENC_EXT_DESKTOP_SIZE);
                    rect.extend_from_slice(&ext_desktop_size_data(c.size));
                    send_update(w, &[rect]).await?;
                }
            }
        }
        Ok(())
    }

    /// Answer the pending update request once there is something to send.
    async fn update(&self, w: &mut (impl AsyncWrite + Unpin), c: &mut Client) -> Result<()> {
        let Some((seq, frame)) = self.gnome.screen.latest() else {
            return Ok(());
        };
        let Some((incremental, req)) = c.pending else {
            return Ok(());
        };
        let size = (frame.width, frame.height);
        if size != c.size {
            c.size = size;
            c.last = None;
            if c.ext_desktop_size || c.desktop_size {
                let mut rect = if c.ext_desktop_size {
                    let mut r = rect_header(0, 0, size.0, size.1, ENC_EXT_DESKTOP_SIZE);
                    r.extend_from_slice(&ext_desktop_size_data(size));
                    r
                } else {
                    rect_header(0, 0, size.0, size.1, ENC_DESKTOP_SIZE)
                };
                rect.shrink_to_fit();
                send_update(w, &[rect]).await?;
                c.pending = None;
                return Ok(());
            }
        }
        let screen = Rect {
            x: 0,
            y: 0,
            w: size.0,
            h: size.1,
        };
        let Some(region) = req.intersect(screen) else {
            c.pending = None;
            return send_update(w, &[]).await;
        };
        let rects = match (&c.last, incremental) {
            (Some(_), true) if seq == c.last_seq => return Ok(()),
            (Some(last), true) => merge_rows(changed_tiles(last, &frame, region)),
            _ => vec![region],
        };
        c.last = Some(frame.clone());
        c.last_seq = seq;
        if rects.is_empty() {
            return Ok(());
        }
        let encoded = tokio::task::block_in_place(|| -> Result<Vec<Vec<u8>>> {
            rects
                .iter()
                .map(|r| {
                    let (enc, data) = if c.zrle {
                        (ENC_ZRLE, c.z.encode(&frame, *r, c.pf)?)
                    } else {
                        (ENC_RAW, encode::raw(&frame, *r, c.pf))
                    };
                    let mut out = rect_header(r.x, r.y, r.w, r.h, enc);
                    out.extend_from_slice(&data);
                    Ok(out)
                })
                .collect()
        })?;
        c.pending = None;
        send_update(w, &encoded).await
    }

    async fn offer_clipboard(
        &self,
        w: &mut (impl AsyncWrite + Unpin),
        c: &Client,
        text: &str,
    ) -> Result<()> {
        if c.ext_clipboard {
            return ext_cut(w, &(CLIP_NOTIFY | CLIP_TEXT).to_be_bytes()).await;
        }
        let latin1: Vec<u8> = text
            .chars()
            .map(|ch| u8::try_from(u32::from(ch)).unwrap_or(b'?'))
            .collect();
        let mut m = vec![3, 0, 0, 0];
        m.extend_from_slice(&(latin1.len() as u32).to_be_bytes());
        m.extend_from_slice(&latin1);
        w.write_all(&m).await?;
        Ok(())
    }

    async fn ext_clipboard(
        &self,
        w: &mut (impl AsyncWrite + Unpin),
        c: &Client,
        flags: u32,
        payload: &[u8],
    ) -> Result<()> {
        let text = flags & CLIP_TEXT != 0;
        if flags & CLIP_CAPS != 0 {
            return Ok(());
        }
        if flags & CLIP_REQUEST != 0 && text {
            let data = provide_payload(&self.hub.current())?;
            let mut m = (CLIP_PROVIDE | CLIP_TEXT).to_be_bytes().to_vec();
            m.extend_from_slice(&data);
            ext_cut(w, &m).await?;
        } else if flags & CLIP_PEEK != 0 {
            ext_cut(w, &(CLIP_NOTIFY | CLIP_TEXT).to_be_bytes()).await?;
        } else if flags & CLIP_NOTIFY != 0 && text {
            ext_cut(w, &(CLIP_REQUEST | CLIP_TEXT).to_be_bytes()).await?;
        } else if flags & CLIP_PROVIDE != 0 && text {
            let t = parse_provide(payload)?;
            self.hub.set(&t, Origin::Browser(c.id));
        }
        Ok(())
    }
}

fn rect_header(x: u32, y: u32, w: u32, h: u32, enc: i32) -> Vec<u8> {
    let mut b = Vec::with_capacity(12);
    for v in [x, y, w, h] {
        b.extend_from_slice(&(v as u16).to_be_bytes());
    }
    b.extend_from_slice(&enc.to_be_bytes());
    b
}

/// One screen with ID 0 covering the whole desktop.
fn ext_desktop_size_data(size: (u32, u32)) -> Vec<u8> {
    let mut b = vec![1, 0, 0, 0];
    b.extend_from_slice(&0u32.to_be_bytes());
    for v in [0, 0, size.0, size.1] {
        b.extend_from_slice(&(v as u16).to_be_bytes());
    }
    b.extend_from_slice(&0u32.to_be_bytes());
    b
}

async fn send_update(w: &mut (impl AsyncWrite + Unpin), rects: &[Vec<u8>]) -> Result<()> {
    let mut m = Vec::with_capacity(4 + rects.iter().map(Vec::len).sum::<usize>());
    m.extend_from_slice(&[0, 0]);
    m.extend_from_slice(&(rects.len() as u16).to_be_bytes());
    for r in rects {
        m.extend_from_slice(r);
    }
    w.write_all(&m).await?;
    Ok(())
}

/// A ServerCutText message of the Extended Clipboard: negative length.
async fn ext_cut(w: &mut (impl AsyncWrite + Unpin), body: &[u8]) -> Result<()> {
    let mut m = vec![3, 0, 0, 0];
    m.extend_from_slice(&(-(body.len() as i32)).to_be_bytes());
    m.extend_from_slice(body);
    w.write_all(&m).await?;
    Ok(())
}

/// Text for a provide message: its length and NUL-terminated UTF-8 with
/// CRLF line ends, in one zlib stream.
fn provide_payload(text: &str) -> Result<Vec<u8>> {
    let mut plain = text
        .replace("\r\n", "\n")
        .replace('\n', "\r\n")
        .into_bytes();
    plain.push(0);
    let mut data = (plain.len() as u32).to_be_bytes().to_vec();
    data.extend_from_slice(&plain);
    let mut z = Compress::new(Compression::default(), true);
    let mut out = Vec::with_capacity(data.len() + 64);
    z.compress_vec(&data, &mut out, FlushCompress::Finish)?;
    Ok(out)
}

fn parse_provide(payload: &[u8]) -> Result<String> {
    let mut z = Decompress::new(true);
    let mut out = Vec::with_capacity(MAX_TEXT_BYTES + 8);
    z.decompress_vec(payload, &mut out, FlushDecompress::Finish)?;
    let len =
        u32::from_be_bytes(out.get(..4).context("short clipboard data")?.try_into()?) as usize;
    let text = out.get(4..4 + len).context("short clipboard text")?;
    let text = text.strip_suffix(&[0]).unwrap_or(text);
    Ok(String::from_utf8_lossy(text).replace("\r\n", "\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vnc_auth_response() {
        // From `openssl enc -des-ecb -K cea6c64ea62e0000 -nopad`: the
        // challenge under "secret" with the bits of each byte reversed.
        let challenge = *b"0123456789abcdef";
        assert_eq!(
            hex(&vnc_response("secret", &challenge)),
            "752440ee2bfcc2a0d9013fd20371e23b"
        );
        assert_ne!(
            vnc_response("secret", &challenge),
            vnc_response("secreT", &challenge)
        );
        // Only the first 8 characters count.
        assert_eq!(
            vnc_response("password12345", &challenge),
            vnc_response("password", &challenge)
        );
    }

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn versions() {
        assert_eq!(client_version(b"RFB 003.008\n").unwrap(), 8);
        assert_eq!(client_version(b"RFB 003.007\n").unwrap(), 7);
        assert_eq!(client_version(b"RFB 003.003\n").unwrap(), 3);
        assert_eq!(client_version(b"RFB 003.889\n").unwrap(), 8);
        assert!(client_version(b"HTTP/1.1 200").is_err());
    }

    #[tokio::test]
    async fn reads_client_messages() {
        let mut b: Vec<u8> = vec![2, 0, 0, 3];
        for e in [ENC_ZRLE, ENC_DESKTOP_SIZE, ENC_EXT_CLIPBOARD] {
            b.extend_from_slice(&e.to_be_bytes());
        }
        b.extend_from_slice(&[3, 1, 0, 0, 0, 0, 4, 0, 3, 0]);
        b.extend_from_slice(&[6, 0, 0, 0, 0, 0, 0, 2, b'h', 0xe9]);
        b.extend_from_slice(&[251, 0, 4, 0, 3, 0, 1, 0]);
        b.extend_from_slice(&[0; 16]);
        let mut r = &b[..];
        assert_eq!(
            read_msg(&mut r).await.unwrap(),
            Some(Msg::Encodings(vec![
                ENC_ZRLE,
                ENC_DESKTOP_SIZE,
                ENC_EXT_CLIPBOARD
            ]))
        );
        assert_eq!(
            read_msg(&mut r).await.unwrap(),
            Some(Msg::Update {
                incremental: true,
                rect: Rect {
                    x: 0,
                    y: 0,
                    w: 1024,
                    h: 768
                }
            })
        );
        assert_eq!(read_msg(&mut r).await.unwrap(), Some(Msg::Cut("hé".into())));
        assert_eq!(read_msg(&mut r).await.unwrap(), Some(Msg::SetDesktopSize));
        assert!(r.is_empty());
        assert!(read_msg(&mut &[99u8][..]).await.is_err());
    }

    #[test]
    fn pointer_events_become_mutter_calls() {
        let mut i = Input::default();
        assert_eq!(i.pointer(0, 10, 20), [PointerCall::Motion(10, 20)]);
        assert_eq!(i.pointer(1, 10, 20), [PointerCall::Button(BTN_LEFT, true)]);
        assert_eq!(
            i.pointer(0, 30, 20),
            [
                PointerCall::Motion(30, 20),
                PointerCall::Button(BTN_LEFT, false)
            ]
        );
        assert_eq!(i.pointer(8, 30, 20), [PointerCall::Axis(AXIS_VERTICAL, -1)]);
        assert_eq!(i.pointer(0, 30, 20), []);
        assert_eq!(
            i.pointer(16 | 4, 30, 20),
            [
                PointerCall::Button(BTN_RIGHT, true),
                PointerCall::Axis(AXIS_VERTICAL, 1)
            ]
        );
    }

    #[test]
    fn extended_clipboard_text() {
        let p = provide_payload("貼上\npaste").unwrap();
        assert_eq!(parse_provide(&p).unwrap(), "貼上\npaste");
        let mut z = Decompress::new(true);
        let mut raw = Vec::with_capacity(64);
        z.decompress_vec(&p, &mut raw, FlushDecompress::Finish)
            .unwrap();
        assert_eq!(&raw[4..], "貼上\r\npaste\0".as_bytes());
        assert_eq!(
            u32::from_be_bytes(raw[..4].try_into().unwrap()) as usize,
            raw.len() - 4
        );
    }

    /// The handshake against recorded client bytes: version, security type
    /// None, shared flag; then ServerInit with the screen's size.
    #[tokio::test(flavor = "multi_thread")]
    async fn handshake_without_password() {
        let (srv, mut cli) = handshake_pair(None);
        let mut b = [0u8; 12];
        cli.read_exact(&mut b).await.unwrap();
        assert_eq!(&b, b"RFB 003.008\n");
        cli.write_all(b"RFB 003.008\n").await.unwrap();
        let mut sec = [0u8; 2];
        cli.read_exact(&mut sec).await.unwrap();
        assert_eq!(sec, [1, SEC_NONE]);
        cli.write_all(&[SEC_NONE]).await.unwrap();
        assert_eq!(cli.read_u32().await.unwrap(), 0);
        cli.write_all(&[1]).await.unwrap();
        assert_eq!(cli.read_u16().await.unwrap(), 8);
        assert_eq!(cli.read_u16().await.unwrap(), 4);
        let mut pf = [0u8; 16];
        cli.read_exact(&mut pf).await.unwrap();
        assert_eq!(pf, PixelFormat::SERVER.to_bytes());
        let n = cli.read_u32().await.unwrap() as usize;
        let mut name = vec![0u8; n];
        cli.read_exact(&mut name).await.unwrap();
        assert_eq!(name, NAME.as_bytes());

        // A full update in Raw.
        cli.write_all(&[3, 0, 0, 0, 0, 0, 0, 8, 0, 4])
            .await
            .unwrap();
        let mut head = [0u8; 4];
        cli.read_exact(&mut head).await.unwrap();
        assert_eq!(head, [0, 0, 0, 1]);
        let mut rect = [0u8; 12];
        cli.read_exact(&mut rect).await.unwrap();
        assert_eq!(rect, [0, 0, 0, 0, 0, 8, 0, 4, 0, 0, 0, 0]);
        let mut px = vec![0u8; 8 * 4 * 4];
        cli.read_exact(&mut px).await.unwrap();
        assert_eq!(&px[..4], [1, 2, 3, 0]);
        drop(cli);
        let _ = srv.await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn wrong_password_is_refused() {
        let (srv, mut cli) = handshake_pair(Some("secret"));
        let mut b = [0u8; 12];
        cli.read_exact(&mut b).await.unwrap();
        cli.write_all(b"RFB 003.008\n").await.unwrap();
        let mut sec = [0u8; 2];
        cli.read_exact(&mut sec).await.unwrap();
        assert_eq!(sec, [1, SEC_VNC]);
        cli.write_all(&[SEC_VNC]).await.unwrap();
        let mut challenge = [0u8; 16];
        cli.read_exact(&mut challenge).await.unwrap();
        cli.write_all(&vnc_response("wrong", &challenge))
            .await
            .unwrap();
        assert_eq!(cli.read_u32().await.unwrap(), 1);
        let n = cli.read_u32().await.unwrap() as usize;
        let mut reason = vec![0u8; n];
        cli.read_exact(&mut reason).await.unwrap();
        assert_eq!(reason, b"Authentication failed");
        assert!(srv.await.unwrap().is_err());

        let (srv, mut cli) = handshake_pair(Some("secret"));
        cli.read_exact(&mut b).await.unwrap();
        cli.write_all(b"RFB 003.008\n").await.unwrap();
        cli.read_exact(&mut sec).await.unwrap();
        cli.write_all(&[SEC_VNC]).await.unwrap();
        cli.read_exact(&mut challenge).await.unwrap();
        cli.write_all(&vnc_response("secret", &challenge))
            .await
            .unwrap();
        assert_eq!(cli.read_u32().await.unwrap(), 0);
        drop(cli);
        let _ = srv.await;
    }

    fn handshake_pair(
        password: Option<&str>,
    ) -> (tokio::task::JoinHandle<Result<()>>, tokio::io::DuplexStream) {
        let cfg = crate::config::Config::from_lookup(|_| None).unwrap();
        let gnome = Gnome::new(&cfg, ClipboardHub::new());
        let mut data = Vec::new();
        for _ in 0..8 * 4 {
            data.extend_from_slice(&[1, 2, 3, 0]);
        }
        gnome.screen.publish(crate::webrtc::capture::Frame {
            width: 8,
            height: 4,
            pix_fmt: "bgr0",
            data,
        });
        let server = Server {
            gnome,
            password: password.map(String::from),
            hub: ClipboardHub::new(),
        };
        let (a, b) = tokio::io::duplex(1 << 16);
        let (r, w) = tokio::io::split(a);
        let srv = tokio::spawn(async move { server.client(r, w).await });
        (srv, b)
    }
}
