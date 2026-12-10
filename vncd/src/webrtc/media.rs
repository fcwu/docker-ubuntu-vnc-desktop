//! Runs capture and encoders while at least one WebRTC peer is connected.
//!
//! One video thread grabs screencopy frames, at most 30 a second, and pipes
//! them into ffmpeg; the H.264 it reads back goes to every peer. A second
//! ffmpeg turns the monitor of the `vncd` sink into Opus. The video encoder
//! restarts when the size changes and when a peer needs a keyframe, which
//! also makes a new peer's first picture arrive at once.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use nix::sys::signal::Signal;
use nix::unistd::Pid;
use tracing::{info, warn};

use super::capture::{Capture, Frame};
use super::{WebRtc, encoder, h264, ogg};
use crate::gnome::screen::Screen;
use crate::procs::{self, Identity};

const FRAME_INTERVAL: Duration = Duration::from_millis(33);
/// An idle screen sends its last picture again this often, so a peer that
/// lost packets recovers.
const REPEAT: Duration = Duration::from_secs(1);
/// Fresh frames sent after each change. The browser shows a picture only
/// when the next one arrives, so without them a change waits for `REPEAT`.
const TAIL_FRAMES: u8 = 2;
/// At most one encoder restart for keyframes in this time.
const KEYFRAME_GAP: Duration = Duration::from_millis(500);

/// Where the pictures come from.
pub enum Source {
    /// labwc's Wayland socket, read with wlr-screencopy.
    Wlr(PathBuf),
    /// GNOME Shell's screen cast.
    Screen(Arc<Screen>),
}

pub struct Settings {
    pub ffmpeg: PathBuf,
    pub source: Source,
    pub runtime_dir: PathBuf,
    pub user: String,
}

/// Start and stop the media session as peers come and go, for the life of
/// the process.
pub fn spawn(webrtc: Arc<WebRtc>, settings: Settings) {
    let settings = Arc::new(settings);
    tokio::spawn(async move {
        let mut connected = webrtc.connected();
        loop {
            if connected.wait_for(|n| *n > 0).await.is_err() {
                return;
            }
            info!("webrtc: starting capture and encoders");
            let stop = Arc::new(AtomicBool::new(false));
            let video = {
                let (w, s, stop) = (webrtc.clone(), settings.clone(), stop.clone());
                std::thread::spawn(move || video_loop(&w, &s, &stop))
            };
            let audio = Audio::start(&webrtc, &settings);
            if connected.wait_for(|n| *n == 0).await.is_err() {
                return;
            }
            info!("webrtc: last peer left, stopping capture and encoders");
            stop.store(true, Ordering::SeqCst);
            drop(audio);
            let _ = tokio::task::spawn_blocking(move || video.join()).await;
        }
    });
}

fn video_loop(webrtc: &Arc<WebRtc>, s: &Settings, stop: &AtomicBool) {
    let mut failing = false;
    while !stop.load(Ordering::SeqCst) {
        let cap: Result<Box<dyn Grab>> = match &s.source {
            Source::Wlr(socket) => Capture::connect(socket).map(|c| Box::new(c) as Box<dyn Grab>),
            Source::Screen(screen) => Ok(Box::new(ScreenGrab {
                screen: screen.clone(),
                seq: 0,
            })),
        };
        match cap {
            Ok(cap) => {
                failing = false;
                if let Err(e) = stream(webrtc, s, stop, cap) {
                    warn!("webrtc: video stopped: {e:#}");
                }
            }
            Err(e) if !failing => {
                warn!("webrtc: cannot capture the screen, retrying: {e:#}");
                failing = true;
            }
            Err(_) => {}
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// A source of frames: with `damage`, the next changed picture or `None`
/// at `deadline`; without, the current picture.
trait Grab {
    fn grab(&mut self, damage: bool, deadline: Instant) -> Result<Option<Frame>>;
}

impl Grab for Capture {
    fn grab(&mut self, damage: bool, deadline: Instant) -> Result<Option<Frame>> {
        Capture::grab(self, damage, deadline)
    }
}

struct ScreenGrab {
    screen: Arc<Screen>,
    seq: u64,
}

impl Grab for ScreenGrab {
    fn grab(&mut self, damage: bool, deadline: Instant) -> Result<Option<Frame>> {
        let next = match (damage, self.screen.latest()) {
            (false, Some(latest)) => Some(latest),
            _ => self.screen.wait_after(self.seq, deadline),
        };
        let Some((seq, f)) = next else {
            if damage {
                return Ok(None);
            }
            anyhow::bail!("GNOME Shell sent no screen picture");
        };
        self.seq = seq;
        Ok(Some(Frame {
            width: f.width,
            height: f.height,
            pix_fmt: f.pix_fmt,
            data: f.data.clone(),
        }))
    }
}

fn stream(
    webrtc: &Arc<WebRtc>,
    s: &Settings,
    stop: &AtomicBool,
    mut cap: Box<dyn Grab>,
) -> Result<()> {
    let mut enc: Option<VideoEncoder> = None;
    let mut last: Option<Frame> = None;
    let mut last_restart = Instant::now() - KEYFRAME_GAP;
    let mut tail = 0u8;
    while !stop.load(Ordering::SeqCst) {
        let want_key = webrtc.take_keyframe_request();
        let started = Instant::now();
        // A full copy when there is nothing to show yet; otherwise wait for
        // damage, at most until the picture is due again.
        let wait_for_damage = last.is_some() && tail == 0;
        let frame = cap.grab(wait_for_damage, started + REPEAT)?;
        match frame {
            Some(f) => {
                tail = if wait_for_damage {
                    TAIL_FRAMES
                } else {
                    tail.saturating_sub(1)
                };
                last = Some(f);
            }
            None => tail = 0,
        }
        let Some(f) = &last else { continue };
        let size_changed = enc.as_ref().is_some_and(|e| !e.fits(f));
        let restart =
            enc.is_none() || size_changed || (want_key && last_restart.elapsed() >= KEYFRAME_GAP);
        if restart {
            drop(enc.take());
            enc = Some(VideoEncoder::start(webrtc, &s.ffmpeg, f)?);
            last_restart = Instant::now();
        } else if want_key {
            // Ask again on the next round.
            webrtc.keyframe_later();
        }
        let e = enc.as_mut().expect("encoder runs");
        if let Err(err) = e.feed(f) {
            warn!("webrtc: video encoder failed: {err}");
            enc = None;
            continue;
        }
        let spent = started.elapsed();
        if spent < FRAME_INTERVAL {
            std::thread::sleep(FRAME_INTERVAL - spent);
        }
    }
    Ok(())
}

struct VideoEncoder {
    width: u32,
    height: u32,
    pix_fmt: &'static str,
    pid: Pid,
    stdin: std::process::ChildStdin,
}

impl VideoEncoder {
    fn start(webrtc: &Arc<WebRtc>, ffmpeg: &PathBuf, f: &Frame) -> Result<Self> {
        let args = encoder::video_args(f.width, f.height, f.pix_fmt);
        info!("webrtc: ffmpeg {}", args.join(" "));
        let mut cmd = Command::new(ffmpeg);
        cmd.args(&args).stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut sp = procs::spawn(&mut cmd, None).context("cannot start ffmpeg")?;
        let stdin = sp.child.stdin.take().expect("stdin is piped");
        let mut stdout = sp.child.stdout.take().expect("stdout is piped");
        let w = webrtc.clone();
        std::thread::spawn(move || {
            let mut split = h264::Splitter::default();
            let mut buf = vec![0u8; 256 * 1024];
            while let Ok(n) = stdout.read(&mut buf) {
                if n == 0 {
                    break;
                }
                for au in split.push(&buf[..n]) {
                    w.send_video(au);
                }
            }
        });
        Ok(Self {
            width: f.width,
            height: f.height,
            pix_fmt: f.pix_fmt,
            pid: sp.pid,
            stdin,
        })
    }

    fn fits(&self, f: &Frame) -> bool {
        (self.width, self.height, self.pix_fmt) == (f.width, f.height, f.pix_fmt)
    }

    fn feed(&mut self, f: &Frame) -> std::io::Result<()> {
        self.stdin.write_all(&f.data)
    }
}

impl Drop for VideoEncoder {
    fn drop(&mut self) {
        procs::signal_group(self.pid, Signal::SIGKILL);
    }
}

struct Audio {
    pid: Pid,
}

impl Audio {
    fn start(webrtc: &Arc<WebRtc>, s: &Settings) -> Option<Self> {
        let ident = match Identity::lookup(&s.user) {
            Ok(i) => i,
            Err(e) => {
                warn!("webrtc: no sound: {e:#}");
                return None;
            }
        };
        let mut cmd = Command::new(&s.ffmpeg);
        cmd.args(encoder::audio_args())
            .env("XDG_RUNTIME_DIR", &s.runtime_dir)
            .env(
                "PULSE_SERVER",
                format!("unix:{}/pulse/native", s.runtime_dir.display()),
            )
            .stdin(Stdio::null())
            .stdout(Stdio::piped());
        let mut sp = match procs::spawn(&mut cmd, Some(&ident)) {
            Ok(sp) => sp,
            Err(e) => {
                warn!("webrtc: no sound: cannot start ffmpeg: {e}");
                return None;
            }
        };
        let mut stdout = sp.child.stdout.take().expect("stdout is piped");
        let w = webrtc.clone();
        std::thread::spawn(move || {
            let mut reader = ogg::OpusReader::default();
            let mut buf = vec![0u8; 16 * 1024];
            while let Ok(n) = stdout.read(&mut buf) {
                if n == 0 {
                    break;
                }
                for p in reader.push(&buf[..n]) {
                    w.send_audio(p);
                }
            }
        });
        Some(Self { pid: sp.pid })
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        procs::signal_group(self.pid, Signal::SIGKILL);
    }
}
