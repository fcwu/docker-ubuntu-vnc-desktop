//! Input method of the labwc flavor, for text from `/api/type`.
//!
//! A thread keeps an `zwp_input_method_v2` on labwc's seat and follows
//! whether the focused program has text input enabled. While it has,
//! [`Ime::commit`] hands composed text to it with `commit_string`, so no
//! keys are simulated. The thread reconnects when labwc restarts.

use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use tracing::{info, warn};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_callback, wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols_misc::zwp_input_method_v2::client::{
    zwp_input_method_manager_v2::ZwpInputMethodManagerV2,
    zwp_input_method_v2::{self, ZwpInputMethodV2},
};

/// Longest piece of text in one `commit_string`, in bytes; a Wayland
/// message holds at most 4096.
const PIECE: usize = 2000;
const RETRY: Duration = Duration::from_secs(1);
const SYNC_TIMEOUT: Duration = Duration::from_secs(2);
/// Quiet time after the program's last text input update before text is
/// committed, and the longest wait for it. labwc stamps the text with the
/// program's text input serial as labwc last saw it; a program such as foot
/// drops text whose serial is older than its own, and it commits a new
/// state each time its cursor moves.
const TEXT_INPUT_QUIET: Duration = Duration::from_millis(50);
const TEXT_INPUT_QUIET_MAX: Duration = Duration::from_millis(500);

#[derive(Default)]
pub struct Ime {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    live: Option<Live>,
    active: bool,
    pending: bool,
    /// Number of `done` events, which `commit` must echo.
    serial: u32,
    /// When the last `done` arrived.
    last_done: Option<Instant>,
}

struct Live {
    conn: Connection,
    qh: QueueHandle<Handler>,
    im: ZwpInputMethodV2,
}

struct Handler {
    ime: Arc<Ime>,
    unavailable: bool,
}

/// Serve `ime` on labwc's socket from now on.
pub fn spawn(ime: Arc<Ime>, socket: PathBuf) {
    let shared = ime;
    std::thread::Builder::new()
        .name("wlime".into())
        .spawn(move || {
            let mut warned = false;
            loop {
                match run(&shared, &socket) {
                    Ok(true) => {
                        warn!("another input method holds labwc's seat; /api/type uses the virtual keyboard");
                        return;
                    }
                    Ok(false) => {
                        info!("input method: labwc went away, reconnecting");
                        warned = false;
                    }
                    Err(e) if !warned => {
                        warn!("input method: {e:#}");
                        warned = true;
                    }
                    Err(_) => {}
                }
                std::thread::sleep(RETRY);
            }
        })
        .expect("spawn input method thread");
}

/// Serve one connection. `Ok(true)` means another input method exists.
fn run(ime: &Arc<Ime>, socket: &PathBuf) -> Result<bool> {
    let conn = Connection::from_socket(UnixStream::connect(socket)?)?;
    let (globals, mut queue) = registry_queue_init::<Handler>(&conn)?;
    let qh = queue.handle();
    let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=7, ()).context("no seat")?;
    let manager: ZwpInputMethodManagerV2 = globals
        .bind(&qh, 1..=1, ())
        .context("labwc offers no zwp_input_method_manager_v2")?;
    let im = manager.get_input_method(&seat, &qh, ());
    {
        let mut inner = ime.lock();
        *inner = Inner {
            live: Some(Live {
                conn: conn.clone(),
                qh: qh.clone(),
                im,
            }),
            ..Inner::default()
        };
    }
    info!("input method ready");
    let mut handler = Handler {
        ime: ime.clone(),
        unavailable: false,
    };
    let result = loop {
        if let Err(e) = queue.blocking_dispatch(&mut handler) {
            break Err(e);
        }
        if handler.unavailable {
            break Ok(());
        }
    };
    *ime.lock() = Inner::default();
    match result {
        Ok(()) => Ok(true),
        Err(_) => Ok(false),
    }
}

impl Ime {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Commit `text` to the focused program if it has text input enabled.
    /// Returns `false`, without sending anything, when it has not.
    pub fn commit(&self, text: &str) -> Result<bool> {
        let started = Instant::now();
        loop {
            let last = self.lock().last_done;
            match quiet_wait(last, Instant::now(), started) {
                Some(d) => std::thread::sleep(d),
                None => break,
            }
        }
        let rx = {
            let inner = self.lock();
            let Some(live) = inner.live.as_ref().filter(|_| inner.active) else {
                return Ok(false);
            };
            for piece in pieces(text, PIECE) {
                live.im.commit_string(piece.to_string());
                live.im.commit(inner.serial);
            }
            // labwc has passed the text on once it answers this.
            let (tx, rx) = mpsc::channel();
            live.conn.display().sync(&live.qh, tx);
            live.conn.flush()?;
            rx
        };
        rx.recv_timeout(SYNC_TIMEOUT)
            .context("labwc did not confirm the text in time")?;
        Ok(true)
    }
}

/// How long to wait before committing, if at all: until
/// [`TEXT_INPUT_QUIET`] after the last update, at most until
/// [`TEXT_INPUT_QUIET_MAX`] after `started`.
fn quiet_wait(last: Option<Instant>, now: Instant, started: Instant) -> Option<Duration> {
    let until = (last? + TEXT_INPUT_QUIET).min(started + TEXT_INPUT_QUIET_MAX);
    (until > now).then(|| until - now)
}

/// `text` split at character boundaries into pieces of at most `max` bytes.
fn pieces(text: &str, max: usize) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut end = rest.len().min(max);
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        out.push(&rest[..end]);
        rest = &rest[end..];
    }
    out
}

impl Dispatch<ZwpInputMethodV2, ()> for Handler {
    fn event(
        h: &mut Self,
        _: &ZwpInputMethodV2,
        ev: zwp_input_method_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_input_method_v2::Event;
        let mut inner = h.ime.lock();
        match ev {
            Event::Activate => inner.pending = true,
            Event::Deactivate => inner.pending = false,
            Event::Done => {
                inner.last_done = Some(Instant::now());
                inner.serial = inner.serial.wrapping_add(1);
                inner.active = inner.pending;
            }
            Event::Unavailable => h.unavailable = true,
            _ => {}
        }
    }
}

impl Dispatch<wl_callback::WlCallback, mpsc::Sender<()>> for Handler {
    fn event(
        _: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        tx: &mpsc::Sender<()>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let _ = tx.send(());
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Handler {
    fn event(
        _: &mut Self,
        _: &wl_seat::WlSeat,
        _: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpInputMethodManagerV2, ()> for Handler {
    fn event(
        _: &mut Self,
        _: &ZwpInputMethodManagerV2,
        _: <ZwpInputMethodManagerV2 as wayland_client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Handler {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_at_character_boundaries() {
        assert_eq!(pieces("", 4), Vec::<&str>::new());
        assert_eq!(pieces("abcde", 2), ["ab", "cd", "e"]);
        // 中 is 3 bytes.
        assert_eq!(pieces("中文a", 4), ["中", "文a"]);
    }

    #[test]
    fn waits_for_text_input_to_settle() {
        let t = Instant::now();
        let ms = Duration::from_millis;
        assert_eq!(quiet_wait(None, t, t), None);
        assert_eq!(quiet_wait(Some(t), t + ms(20), t + ms(20)), Some(ms(30)));
        assert_eq!(quiet_wait(Some(t), t + ms(60), t + ms(60)), None);
        // Updates that never stop delay the text by at most the maximum.
        assert_eq!(quiet_wait(Some(t + ms(490)), t + ms(490), t), Some(ms(10)));
        assert_eq!(quiet_wait(Some(t + ms(600)), t + ms(600), t), None);
    }

    #[test]
    fn nothing_to_commit_without_text_input() {
        let ime = Ime::default();
        assert!(!ime.commit("中文").unwrap());
    }
}
