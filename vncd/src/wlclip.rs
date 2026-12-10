//! Bridge between the Wayland clipboard of the labwc flavor and the
//! [`ClipboardHub`], through the wlr data-control protocol.
//!
//! A dedicated thread holds a Wayland connection (pure Rust, no
//! libwayland). A new clipboard selection from a desktop program is read as
//! text and published to the hub. Text from a browser makes `vncd` the
//! owner of the clipboard and the primary selection. The thread reconnects
//! whenever labwc goes away (e.g. `/api/reset`).

use std::collections::HashMap;
use std::io::{Read as _, Write as _};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use tokio::sync::broadcast::error::TryRecvError;
use tracing::{info, warn};
use wayland_client::backend::ObjectId;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_seat::WlSeat};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, event_created_child};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1::{self, ZwlrDataControlOfferV1},
    zwlr_data_control_source_v1::{self, ZwlrDataControlSourceV1},
};

use crate::clipboard::{ClipboardHub, MAX_TEXT_BYTES, Origin};

/// How long a selection owner gets to deliver its text.
const READ_TIMEOUT: Duration = Duration::from_secs(2);
const RECONNECT_DELAY: Duration = Duration::from_secs(1);

/// MIME types `vncd` offers when it owns a selection.
pub const SERVED_MIMES: [&str; 5] = [
    "text/plain;charset=utf-8",
    "text/plain",
    "UTF8_STRING",
    "STRING",
    "TEXT",
];

/// The text type to read from a selection that offers `mimes`, best first.
pub fn pick_mime<S: AsRef<str>>(mimes: &[S]) -> Option<&str> {
    let rank = |m: &str| -> Option<u8> {
        let lower = m.to_ascii_lowercase();
        match lower.replace(' ', "").as_str() {
            "text/plain;charset=utf-8" => Some(0),
            "utf8_string" => Some(1),
            "text/plain" => Some(2),
            "text" => Some(3),
            "string" => Some(4),
            _ => None,
        }
    };
    mimes
        .iter()
        .map(AsRef::as_ref)
        .filter_map(|m| rank(m).map(|r| (r, m)))
        .min_by_key(|(r, _)| *r)
        .map(|(_, m)| m)
}

/// `STRING` is Latin-1; every other text type is UTF-8.
fn decode(mime: &str, bytes: &[u8]) -> String {
    if mime == "STRING" {
        bytes.iter().map(|&b| char::from(b)).collect()
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// Run the bridge on its own thread for the life of the process. `socket`
/// is labwc's Wayland socket.
pub fn spawn(hub: Arc<ClipboardHub>, socket: PathBuf) {
    let spawned = std::thread::Builder::new()
        .name("wlclip".into())
        .spawn(move || {
            let mut failing = false;
            loop {
                match Bridge::connect(hub.clone(), &socket) {
                    Ok(mut b) => {
                        info!("clipboard: watching the Wayland clipboard");
                        failing = false;
                        if let Err(e) = b.run() {
                            warn!("clipboard: Wayland connection lost: {e:#}");
                        }
                    }
                    Err(e) => {
                        if !failing {
                            warn!(
                                "clipboard: cannot connect to {}, retrying: {e:#}",
                                socket.display()
                            );
                            failing = true;
                        }
                    }
                }
                std::thread::sleep(RECONNECT_DELAY);
            }
        });
    if let Err(e) = spawned {
        warn!("clipboard: cannot start the Wayland bridge: {e}");
    }
}

/// MIME types an offer announced.
type Mimes = Mutex<Vec<String>>;

#[derive(Default)]
struct State {
    /// The clipboard selection and its offer, replaced on every change.
    selection: Option<ZwlrDataControlOfferV1>,
    primary: Option<ZwlrDataControlOfferV1>,
    /// A new clipboard selection not read yet.
    changed: bool,
    /// Our sources while we own the clipboard or the primary selection.
    sources: HashMap<ObjectId, ZwlrDataControlSourceV1>,
    clipboard_source: Option<ObjectId>,
}

struct Bridge {
    conn: Connection,
    queue: EventQueue<State>,
    qh: QueueHandle<State>,
    manager: ZwlrDataControlManagerV1,
    device: ZwlrDataControlDeviceV1,
    hub: Arc<ClipboardHub>,
    state: State,
}

impl Bridge {
    fn connect(hub: Arc<ClipboardHub>, socket: &std::path::Path) -> Result<Self> {
        let stream = UnixStream::connect(socket)?;
        let conn = Connection::from_socket(stream)?;
        let (globals, mut queue) = registry_queue_init::<State>(&conn)?;
        let qh = queue.handle();
        let seat: WlSeat = globals.bind(&qh, 1..=1, ()).context("no wl_seat")?;
        let manager: ZwlrDataControlManagerV1 = globals
            .bind(&qh, 1..=2, ())
            .context("labwc offers no zwlr_data_control_manager_v1")?;
        let device = manager.get_data_device(&seat, &qh, ());
        let mut state = State::default();
        queue.roundtrip(&mut state)?;
        let mut b = Self {
            conn,
            queue,
            qh,
            manager,
            device,
            hub,
            state,
        };
        // labwc lost its clipboard when it restarted; give it the browser's text.
        let current = b.hub.current();
        if b.state.selection.is_none() && !current.is_empty() {
            b.own(current);
        }
        Ok(b)
    }

    fn run(&mut self) -> Result<()> {
        let mut changes = self.hub.subscribe();
        loop {
            self.queue.dispatch_pending(&mut self.state)?;
            if std::mem::take(&mut self.state.changed) && self.state.clipboard_source.is_none() {
                self.read_selection();
            }
            loop {
                match changes.try_recv() {
                    Ok(c) if matches!(c.origin, Origin::Browser(_)) => self.own(c.text),
                    Ok(_) => {}
                    Err(TryRecvError::Lagged(_)) => self.own(self.hub.current()),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Closed) => return Ok(()),
                }
            }
            self.conn.flush()?;
            let Some(guard) = self.queue.prepare_read() else {
                continue;
            };
            let mut fds = [PollFd::new(guard.connection_fd(), PollFlags::POLLIN)];
            match poll(&mut fds, PollTimeout::from(100u8)) {
                Ok(n) if n > 0 => {
                    guard.read()?;
                }
                Ok(_) | Err(nix::errno::Errno::EINTR) => {}
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// Read the current clipboard selection and publish it.
    fn read_selection(&mut self) {
        let Some(offer) = self.state.selection.clone() else {
            return;
        };
        let mimes = offer
            .data::<Mimes>()
            .map(|m| m.lock().unwrap().clone())
            .unwrap_or_default();
        let Some(mime) = pick_mime(&mimes).map(str::to_string) else {
            return;
        };
        match self.receive(&offer, &mime) {
            Ok(Some(bytes)) => {
                self.hub.set(&decode(&mime, &bytes), Origin::Desktop);
            }
            Ok(None) => {}
            Err(e) => warn!("clipboard: cannot read the selection: {e:#}"),
        }
    }

    fn receive(&self, offer: &ZwlrDataControlOfferV1, mime: &str) -> Result<Option<Vec<u8>>> {
        let (mut reader, writer) = std::io::pipe()?;
        offer.receive(mime.to_string(), writer.as_fd());
        self.conn.flush()?;
        drop(writer);
        let deadline = Instant::now() + READ_TIMEOUT;
        let mut out = Vec::new();
        let mut buf = [0u8; 16 * 1024];
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                warn!("clipboard: selection owner did not deliver its text in time");
                return Ok(None);
            }
            let ms = u16::try_from(left.as_millis()).unwrap_or(u16::MAX);
            let mut fds = [PollFd::new(reader.as_fd(), PollFlags::POLLIN)];
            match poll(&mut fds, PollTimeout::from(ms)) {
                Ok(0) | Err(nix::errno::Errno::EINTR) => continue,
                Ok(_) => {}
                Err(e) => return Err(e.into()),
            }
            let n = reader.read(&mut buf)?;
            if n == 0 {
                return Ok(Some(out));
            }
            out.extend_from_slice(&buf[..n]);
            if out.len() > MAX_TEXT_BYTES {
                warn!("clipboard: ignoring a selection over {MAX_TEXT_BYTES} bytes");
                return Ok(None);
            }
        }
    }

    /// Own the clipboard and the primary selection with `text`.
    fn own(&mut self, text: Arc<str>) {
        for (_, s) in self.state.sources.drain() {
            s.destroy();
        }
        let clipboard = self.source(text.clone());
        self.device.set_selection(Some(&clipboard));
        self.state.clipboard_source = Some(clipboard.id());
        self.state.sources.insert(clipboard.id(), clipboard);
        if self.manager.version() >= 2 {
            let primary = self.source(text);
            self.device.set_primary_selection(Some(&primary));
            self.state.sources.insert(primary.id(), primary);
        }
    }

    fn source(&self, text: Arc<str>) -> ZwlrDataControlSourceV1 {
        let source = self.manager.create_data_source(&self.qh, text);
        for m in SERVED_MIMES {
            source.offer(m.to_string());
        }
        source
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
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

impl Dispatch<WlSeat, ()> for State {
    fn event(
        _: &mut Self,
        _: &WlSeat,
        _: <WlSeat as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrDataControlManagerV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZwlrDataControlManagerV1,
        _: <ZwlrDataControlManagerV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrDataControlDeviceV1, ()> for State {
    fn event(
        st: &mut Self,
        _: &ZwlrDataControlDeviceV1,
        ev: zwlr_data_control_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match ev {
            zwlr_data_control_device_v1::Event::Selection { id } => {
                if let Some(old) = std::mem::replace(&mut st.selection, id) {
                    old.destroy();
                }
                st.changed = st.selection.is_some();
            }
            zwlr_data_control_device_v1::Event::PrimarySelection { id } => {
                if let Some(old) = std::mem::replace(&mut st.primary, id) {
                    old.destroy();
                }
            }
            _ => {}
        }
    }

    event_created_child!(State, ZwlrDataControlDeviceV1, [
        zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ZwlrDataControlOfferV1, Mutex::new(Vec::new())),
    ]);
}

impl Dispatch<ZwlrDataControlOfferV1, Mimes> for State {
    fn event(
        _: &mut Self,
        _: &ZwlrDataControlOfferV1,
        ev: zwlr_data_control_offer_v1::Event,
        mimes: &Mimes,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_data_control_offer_v1::Event::Offer { mime_type } = ev {
            mimes.lock().unwrap().push(mime_type);
        }
    }
}

impl Dispatch<ZwlrDataControlSourceV1, Arc<str>> for State {
    fn event(
        st: &mut Self,
        source: &ZwlrDataControlSourceV1,
        ev: zwlr_data_control_source_v1::Event,
        text: &Arc<str>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match ev {
            zwlr_data_control_source_v1::Event::Send { mime_type, fd } => {
                let bytes: Vec<u8> = if mime_type == "STRING" {
                    text.chars()
                        .map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?'))
                        .collect()
                } else {
                    text.as_bytes().to_vec()
                };
                // A slow reader must not stall the event loop.
                std::thread::spawn(move || {
                    let _ = std::fs::File::from(fd).write_all(&bytes);
                });
            }
            zwlr_data_control_source_v1::Event::Cancelled => {
                let id = source.id();
                if st.clipboard_source.as_ref() == Some(&id) {
                    st.clipboard_source = None;
                }
                if let Some(s) = st.sources.remove(&id) {
                    s.destroy();
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_utf8_text() {
        let offered = [
            "image/png",
            "text/plain",
            "text/plain;charset=utf-8",
            "UTF8_STRING",
        ];
        assert_eq!(pick_mime(&offered), Some("text/plain;charset=utf-8"));
    }

    #[test]
    fn falls_back_to_x11_names() {
        // Xwayland programs offer the X11 target names.
        assert_eq!(
            pick_mime(&["TARGETS", "UTF8_STRING", "STRING"]),
            Some("UTF8_STRING")
        );
        assert_eq!(pick_mime(&["STRING"]), Some("STRING"));
    }

    #[test]
    fn charset_spelling_and_case() {
        assert_eq!(
            pick_mime(&["text/plain;charset=UTF-8"]),
            Some("text/plain;charset=UTF-8")
        );
    }

    #[test]
    fn no_text() {
        assert_eq!(pick_mime(&["image/png", "text/uri-list"]), None);
        assert_eq!(pick_mime::<&str>(&[]), None);
    }

    #[test]
    fn served_types_are_picked_back() {
        // Our own offer must read as UTF-8 text.
        assert_eq!(pick_mime(&SERVED_MIMES), Some("text/plain;charset=utf-8"));
    }
}
