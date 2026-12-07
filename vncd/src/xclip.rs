//! Bridge between the X `CLIPBOARD` selection on `:1` and the
//! [`ClipboardHub`].
//!
//! A dedicated thread holds a plain X connection (x11rb, no libxcb):
//! XFIXES reports new owners of `CLIPBOARD`, whose text is read as
//! `UTF8_STRING` (or `STRING`) and published to the hub. Text from a
//! browser makes `vncd` the owner of `CLIPBOARD` and `PRIMARY`.

use std::os::fd::AsFd;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use tokio::sync::broadcast::error::TryRecvError;
use tracing::{info, warn};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, PropMode, Property,
    SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent, Timestamp, Window,
    WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{COPY_DEPTH_FROM_PARENT, CURRENT_TIME, NONE};

use crate::clipboard::{ClipboardHub, MAX_TEXT_BYTES, Origin};
use crate::config::DISPLAY;

/// How long a selection owner gets to deliver its text.
const READ_TIMEOUT: Duration = Duration::from_secs(2);
const RECONNECT_DELAY: Duration = Duration::from_secs(1);

/// Selection targets that `vncd` serves when it owns a selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Targets,
    Utf8String,
    String,
    Text,
    TextPlainUtf8,
}

/// The targets listed in a `TARGETS` reply, `TARGETS` included.
pub const SERVED_TARGETS: [Target; 5] = [
    Target::Targets,
    Target::Utf8String,
    Target::String,
    Target::Text,
    Target::TextPlainUtf8,
];

/// Encode `text` for a data target: returns whether the property type is
/// `STRING` (Latin-1) rather than `UTF8_STRING`, and the bytes.
/// `TARGETS` is not a data target and gives `None`.
pub fn encode(target: Target, text: &str) -> Option<(bool, Vec<u8>)> {
    match target {
        Target::Targets => None,
        Target::String => Some((
            true,
            text.chars()
                .map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?'))
                .collect(),
        )),
        Target::Utf8String | Target::Text | Target::TextPlainUtf8 => {
            Some((false, text.as_bytes().to_vec()))
        }
    }
}

/// Decode selection data of type `STRING` (`latin1 = true`) or
/// `UTF8_STRING`.
pub fn decode(latin1: bool, data: &[u8]) -> String {
    if latin1 {
        data.iter().map(|&b| char::from(b)).collect()
    } else {
        String::from_utf8_lossy(data).into_owned()
    }
}

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        CLIPBOARD,
        TARGETS,
        UTF8_STRING,
        TEXT,
        INCR,
        TEXT_PLAIN_UTF8: b"text/plain;charset=utf-8",
        VNCD_CLIPBOARD,
    }
}

impl Atoms {
    fn target(&self, atom: Atom) -> Option<Target> {
        Some(match atom {
            a if a == self.TARGETS => Target::Targets,
            a if a == self.UTF8_STRING => Target::Utf8String,
            a if a == u32::from(AtomEnum::STRING) => Target::String,
            a if a == self.TEXT => Target::Text,
            a if a == self.TEXT_PLAIN_UTF8 => Target::TextPlainUtf8,
            _ => return None,
        })
    }

    fn atom(&self, target: Target) -> Atom {
        match target {
            Target::Targets => self.TARGETS,
            Target::Utf8String => self.UTF8_STRING,
            Target::String => AtomEnum::STRING.into(),
            Target::Text => self.TEXT,
            Target::TextPlainUtf8 => self.TEXT_PLAIN_UTF8,
        }
    }
}

/// Run the bridge on its own thread for the life of the process,
/// reconnecting whenever the X server goes away (e.g. `/api/reset`).
pub fn spawn(hub: Arc<ClipboardHub>) {
    let spawned = std::thread::Builder::new()
        .name("xclip".into())
        .spawn(move || {
            let mut failing = false;
            loop {
                match Bridge::connect(hub.clone()) {
                    Ok(mut b) => {
                        info!("clipboard: watching CLIPBOARD on {DISPLAY}");
                        failing = false;
                        if let Err(e) = b.run() {
                            warn!("clipboard: X connection lost: {e:#}");
                        }
                    }
                    Err(e) => {
                        if !failing {
                            warn!("clipboard: cannot connect to {DISPLAY}, retrying: {e:#}");
                            failing = true;
                        }
                    }
                }
                std::thread::sleep(RECONNECT_DELAY);
            }
        });
    if let Err(e) = spawned {
        warn!("clipboard: cannot start the X bridge: {e}");
    }
}

/// A transfer from another selection owner into our window property.
struct Read {
    target: Target,
    deadline: Instant,
    /// `Some` once the owner switched to an INCR transfer.
    incr: Option<Vec<u8>>,
}

struct Bridge {
    conn: RustConnection,
    atoms: Atoms,
    win: Window,
    hub: Arc<ClipboardHub>,
    /// Text we serve while we own `CLIPBOARD` and/or `PRIMARY`.
    owned: Option<Arc<str>>,
    owns: [bool; 2],
    read: Option<Read>,
}

impl Bridge {
    fn connect(hub: Arc<ClipboardHub>) -> Result<Self> {
        let (conn, screen) = RustConnection::connect(Some(DISPLAY))?;
        let root = conn.setup().roots[screen].root;
        let win = conn.generate_id()?;
        conn.create_window(
            COPY_DEPTH_FROM_PARENT,
            win,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )?;
        let atoms = Atoms::new(&conn)?.reply()?;
        conn.xfixes_query_version(5, 0)?
            .reply()
            .context("XFIXES is missing")?;
        conn.xfixes_select_selection_input(
            win,
            atoms.CLIPBOARD,
            SelectionEventMask::SET_SELECTION_OWNER,
        )?;
        conn.flush()?;
        Ok(Self {
            conn,
            atoms,
            win,
            hub,
            owned: None,
            owns: [false; 2],
            read: None,
        })
    }

    fn run(&mut self) -> Result<()> {
        let mut changes = self.hub.subscribe();
        loop {
            while let Some(ev) = self.conn.poll_for_event()? {
                self.handle(ev)?;
            }
            loop {
                match changes.try_recv() {
                    Ok(c) if matches!(c.origin, Origin::Browser(_)) => self.own(c.text)?,
                    Ok(_) => {}
                    Err(TryRecvError::Lagged(_)) => self.own(self.hub.current())?,
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Closed) => return Ok(()),
                }
            }
            if self
                .read
                .as_ref()
                .is_some_and(|r| Instant::now() > r.deadline)
            {
                warn!("clipboard: selection owner did not deliver its text in time");
                self.read = None;
            }
            self.conn.flush()?;
            let mut fds = [PollFd::new(self.conn.stream().as_fd(), PollFlags::POLLIN)];
            match poll(&mut fds, PollTimeout::from(100u8)) {
                Ok(_) | Err(nix::errno::Errno::EINTR) => {}
                Err(e) => return Err(e.into()),
            }
        }
    }

    fn selections(&self) -> [Atom; 2] {
        [self.atoms.CLIPBOARD, AtomEnum::PRIMARY.into()]
    }

    fn own(&mut self, text: Arc<str>) -> Result<()> {
        self.owned = Some(text);
        for (i, sel) in self.selections().into_iter().enumerate() {
            self.conn.set_selection_owner(self.win, sel, CURRENT_TIME)?;
            self.owns[i] = true;
        }
        Ok(())
    }

    fn handle(&mut self, ev: Event) -> Result<()> {
        match ev {
            Event::XfixesSelectionNotify(e) if e.owner != self.win && e.owner != NONE => {
                self.start_read(Target::Utf8String, e.selection_timestamp)?;
            }
            Event::SelectionNotify(e) if e.requestor == self.win && self.read.is_some() => {
                if e.property == NONE {
                    let target = self.read.take().map(|r| r.target);
                    if target == Some(Target::Utf8String) {
                        self.start_read(Target::String, e.time)?;
                    }
                } else {
                    self.read_property(true)?;
                }
            }
            Event::PropertyNotify(e)
                if e.window == self.win
                    && e.atom == self.atoms.VNCD_CLIPBOARD
                    && e.state == Property::NEW_VALUE
                    && self.read.as_ref().is_some_and(|r| r.incr.is_some()) =>
            {
                self.read_property(false)?;
            }
            Event::SelectionRequest(e) => self.answer(&e)?,
            Event::SelectionClear(e) => {
                for (i, sel) in self.selections().into_iter().enumerate() {
                    if e.selection == sel {
                        self.owns[i] = false;
                    }
                }
                if self.owns == [false; 2] {
                    self.owned = None;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn start_read(&mut self, target: Target, time: Timestamp) -> Result<()> {
        self.conn.convert_selection(
            self.win,
            self.atoms.CLIPBOARD,
            self.atoms.atom(target),
            self.atoms.VNCD_CLIPBOARD,
            time,
        )?;
        self.read = Some(Read {
            target,
            deadline: Instant::now() + READ_TIMEOUT,
            incr: None,
        });
        Ok(())
    }

    /// Read (and delete) our property: the whole text after
    /// SelectionNotify, or the next INCR chunk after PropertyNotify.
    fn read_property(&mut self, first: bool) -> Result<()> {
        let max_words = u32::try_from(MAX_TEXT_BYTES / 4 + 1).unwrap_or(u32::MAX);
        let reply = self
            .conn
            .get_property(
                true,
                self.win,
                self.atoms.VNCD_CLIPBOARD,
                AtomEnum::ANY,
                0,
                max_words,
            )?
            .reply()?;
        let Some(read) = self.read.as_mut() else {
            return Ok(());
        };
        if first && reply.type_ == self.atoms.INCR {
            // Deleting the property above asked the owner for the first chunk.
            read.incr = Some(Vec::new());
            read.deadline = Instant::now() + READ_TIMEOUT;
            return Ok(());
        }
        let latin1 = reply.type_ == u32::from(AtomEnum::STRING);
        let done = match read.incr.as_mut() {
            Some(buf) if !reply.value.is_empty() => {
                buf.extend_from_slice(&reply.value);
                read.deadline = Instant::now() + READ_TIMEOUT;
                if buf.len() > MAX_TEXT_BYTES {
                    warn!("clipboard: desktop selection is over {MAX_TEXT_BYTES} bytes, ignored");
                    self.read = None;
                }
                return Ok(());
            }
            Some(buf) => std::mem::take(buf),
            None if reply.bytes_after > 0 => {
                warn!("clipboard: desktop selection is over {MAX_TEXT_BYTES} bytes, ignored");
                self.read = None;
                return Ok(());
            }
            None => reply.value,
        };
        let latin1 = latin1 || read.target == Target::String;
        self.read = None;
        self.hub.set(&decode(latin1, &done), Origin::Desktop);
        Ok(())
    }

    fn answer(&self, e: &SelectionRequestEvent) -> Result<()> {
        // Obsolete requestors pass None and expect the target as property.
        let property = if e.property == NONE {
            e.target
        } else {
            e.property
        };
        let ours = self.selections().contains(&e.selection);
        let target = self.atoms.target(e.target);
        let ok = match (&self.owned, target) {
            (Some(_), Some(Target::Targets)) if ours => {
                let list: Vec<Atom> = SERVED_TARGETS.iter().map(|t| self.atoms.atom(*t)).collect();
                self.conn.change_property32(
                    PropMode::REPLACE,
                    e.requestor,
                    property,
                    AtomEnum::ATOM,
                    &list,
                )?;
                true
            }
            (Some(text), Some(t)) if ours => match encode(t, text) {
                Some((latin1, bytes)) => {
                    let ty = if latin1 {
                        AtomEnum::STRING.into()
                    } else {
                        self.atoms.UTF8_STRING
                    };
                    self.conn.change_property8(
                        PropMode::REPLACE,
                        e.requestor,
                        property,
                        ty,
                        &bytes,
                    )?;
                    true
                }
                None => false,
            },
            _ => false,
        };
        let notify = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: e.time,
            requestor: e.requestor,
            selection: e.selection,
            target: e.target,
            property: if ok { property } else { NONE },
        };
        self.conn
            .send_event(false, e.requestor, EventMask::NO_EVENT, notify)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_targets_carry_utf8() {
        for t in [Target::Utf8String, Target::Text, Target::TextPlainUtf8] {
            assert_eq!(
                encode(t, "中文 a"),
                Some((false, "中文 a".as_bytes().to_vec())),
                "{t:?}"
            );
        }
    }

    #[test]
    fn string_target_is_latin1() {
        assert_eq!(
            encode(Target::String, "aé中"),
            Some((true, vec![b'a', 0xe9, b'?']))
        );
    }

    #[test]
    fn targets_is_not_data() {
        assert_eq!(encode(Target::Targets, "x"), None);
        assert_eq!(SERVED_TARGETS[0], Target::Targets);
    }

    #[test]
    fn decoding() {
        assert_eq!(decode(false, "桌面".as_bytes()), "桌面");
        assert_eq!(decode(true, &[b'a', 0xe9]), "aé");
        assert_eq!(decode(false, &[b'a', 0xff]), "a\u{fffd}");
    }
}
