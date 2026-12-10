//! The latest picture of GNOME Shell's virtual monitor, shared by the VNC
//! server, the WebRTC encoder and the agent's screenshots.

use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use tokio::sync::watch;

use crate::webrtc::capture::Frame;

/// Side of the square tiles that changes are found in.
pub const TILE: u32 = 64;
/// GStreamer's `BGRx`: bytes B, G, R, unused.
pub const PIX_FMT: &str = "bgr0";

#[derive(Default)]
struct State {
    frame: Option<Arc<Frame>>,
    seq: u64,
}

pub struct Screen {
    state: Mutex<State>,
    cond: Condvar,
    /// The sequence number of the latest change, for async waiters.
    seq: watch::Sender<u64>,
}

impl Default for Screen {
    fn default() -> Self {
        Self {
            state: Mutex::default(),
            cond: Condvar::new(),
            seq: watch::channel(0).0,
        }
    }
}

impl Screen {
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.seq.subscribe()
    }

    /// Replace the picture and wake everyone waiting for a newer one.
    pub fn publish(&self, frame: Frame) {
        let mut s = self.state.lock().unwrap();
        s.frame = Some(Arc::new(frame));
        s.seq += 1;
        self.seq.send_replace(s.seq);
        self.cond.notify_all();
    }

    /// Forget the picture, e.g. when GNOME Shell went away.
    pub fn clear(&self) {
        let mut s = self.state.lock().unwrap();
        s.frame = None;
        s.seq += 1;
        self.seq.send_replace(s.seq);
        self.cond.notify_all();
    }

    pub fn latest(&self) -> Option<(u64, Arc<Frame>)> {
        let s = self.state.lock().unwrap();
        s.frame.clone().map(|f| (s.seq, f))
    }

    pub fn size(&self) -> Option<(u32, u32)> {
        self.latest().map(|(_, f)| (f.width, f.height))
    }

    /// The first picture after `seq`, waiting at most until `deadline`.
    pub fn wait_after(&self, seq: u64, deadline: Instant) -> Option<(u64, Arc<Frame>)> {
        let mut s = self.state.lock().unwrap();
        loop {
            if s.seq > seq
                && let Some(f) = &s.frame
            {
                return Some((s.seq, f.clone()));
            }
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            s = self.cond.wait_timeout(s, deadline - now).unwrap().0;
        }
    }
}

/// A rectangle in screen pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub fn intersect(self, o: Rect) -> Option<Rect> {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = (self.x + self.w).min(o.x + o.w);
        let y1 = (self.y + self.h).min(o.y + o.h);
        (x1 > x0 && y1 > y0).then(|| Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        })
    }
}

/// The tiles of `region` that differ between two frames of the same size,
/// cut to the region. Both frames use 4 bytes per pixel without padding.
pub fn changed_tiles(old: &Frame, new: &Frame, region: Rect) -> Vec<Rect> {
    let w = new.width;
    let stride = w as usize * 4;
    let mut out = Vec::new();
    let mut ty = region.y / TILE * TILE;
    while ty < region.y + region.h {
        let mut tx = region.x / TILE * TILE;
        while tx < region.x + region.w {
            let tile = Rect {
                x: tx,
                y: ty,
                w: TILE.min(w - tx),
                h: TILE.min(new.height - ty),
            };
            if let Some(r) = tile.intersect(region) {
                let differs = (r.y..r.y + r.h).any(|y| {
                    let a = y as usize * stride + r.x as usize * 4;
                    let b = a + r.w as usize * 4;
                    old.data[a..b] != new.data[a..b]
                });
                if differs {
                    out.push(r);
                }
            }
            tx += TILE;
        }
        ty += TILE;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn frame(w: u32, h: u32) -> Frame {
        Frame {
            width: w,
            height: h,
            pix_fmt: PIX_FMT,
            data: vec![0; (w * h * 4) as usize],
        }
    }

    fn poke(f: &mut Frame, x: u32, y: u32) {
        let i = ((y * f.width + x) * 4) as usize;
        f.data[i] ^= 0xff;
    }

    #[test]
    fn finds_changed_tiles_only() {
        let full = Rect {
            x: 0,
            y: 0,
            w: 200,
            h: 130,
        };
        let a = frame(200, 130);
        let mut b = frame(200, 130);
        assert!(changed_tiles(&a, &b, full).is_empty());
        poke(&mut b, 70, 10);
        poke(&mut b, 199, 129);
        assert_eq!(
            changed_tiles(&a, &b, full),
            [
                Rect {
                    x: 64,
                    y: 0,
                    w: 64,
                    h: 64
                },
                Rect {
                    x: 192,
                    y: 128,
                    w: 8,
                    h: 2
                }
            ]
        );
        // A change outside the requested region is not reported.
        let left = Rect {
            x: 0,
            y: 0,
            w: 60,
            h: 130,
        };
        assert!(changed_tiles(&a, &b, left).is_empty());
        let part = Rect {
            x: 100,
            y: 5,
            w: 10,
            h: 10,
        };
        poke(&mut b, 105, 8);
        assert_eq!(changed_tiles(&a, &b, part), [part]);
    }

    #[test]
    fn waiters_get_newer_frames() {
        let s = Arc::new(Screen::default());
        assert!(s.latest().is_none());
        let soon = Instant::now() + Duration::from_millis(20);
        assert!(s.wait_after(0, soon).is_none());
        let t = {
            let s = s.clone();
            std::thread::spawn(move || s.wait_after(0, Instant::now() + Duration::from_secs(5)))
        };
        std::thread::sleep(Duration::from_millis(20));
        s.publish(frame(4, 4));
        let (seq, f) = t.join().unwrap().expect("woken by publish");
        assert_eq!((seq, f.width), (1, 4));
        assert_eq!(s.size(), Some((4, 4)));
        assert!(s.wait_after(seq, Instant::now()).is_none());
        s.clear();
        assert!(s.latest().is_none());
    }
}
