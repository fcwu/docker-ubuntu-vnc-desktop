//! Agent API of the labwc flavor.
//!
//! Each call opens its own Wayland connection, so a labwc restart costs
//! nothing but the call that was running. Pointer input goes through the
//! wlr virtual pointer, keys and text through a virtual keyboard with a
//! generated keymap ([`crate::wlkeys`]), the window list comes from
//! foreign-toplevel and screenshots from screencopy. `/api/type` prefers
//! the input method ([`crate::wlime`]) when the focused program has text
//! input.

use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use tracing::debug;
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_pointer::{Axis, AxisSource, ButtonState};
use wayland_client::protocol::{wl_output, wl_registry, wl_seat};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, event_created_child,
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self, ZwlrForeignToplevelHandleV1},
    zwlr_foreign_toplevel_manager_v1::{self, ZwlrForeignToplevelManagerV1},
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

use crate::agent::{self, Agent, Picture, PixelFormat, Step, Watch, Window, WindowList};
use crate::webrtc::capture::{Capture, Frame};
use crate::wlime::Ime;
use crate::wlkeys::{self, Page};

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;
/// Scroll distance of one wheel click, as libinput reports it.
const WHEEL_STEP: f64 = 15.0;
const XKB_V1: u32 = 1;
/// Time for programs to bind `wl_keyboard` or `wl_pointer` after the seat
/// gains that capability; keys sent before are lost.
const CAPABILITY_SETTLE: Duration = Duration::from_millis(200);

pub struct WlAgent {
    socket: PathBuf,
    ime: Option<Arc<Ime>>,
    lock: Mutex<()>,
}

impl WlAgent {
    pub fn new(socket: PathBuf, ime: Option<Arc<Ime>>) -> Self {
        Self {
            socket,
            ime,
            lock: Mutex::new(()),
        }
    }

    fn session(&self) -> Result<Session> {
        Session::connect(&self.socket)
    }
}

impl Agent for WlAgent {
    fn screen_size(&self) -> Result<(u32, u32)> {
        self.session()?.size()
    }

    fn picture(&self) -> Result<Picture> {
        let mut cap = Capture::connect(&self.socket)?;
        let frame = cap
            .grab(false, Instant::now() + Duration::from_secs(2))?
            .context("labwc sent no screen picture in time")?;
        Ok(Picture {
            width: frame.width,
            height: frame.height,
            rgb: frame_rgb(&frame)?,
        })
    }

    fn watch(&self) -> Result<Box<dyn Watch>> {
        Ok(Box::new(WlWatch {
            cap: Capture::connect(&self.socket)?,
            first: true,
        }))
    }

    fn run(&self, steps: &[Step]) -> Result<()> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = self.session()?;
        let size = s.size()?;
        let mut input = Input::new(&mut s, size, steps);
        let result = steps.iter().try_for_each(|step| input.step(step));
        let closed = input.close();
        result.and(closed)
    }

    fn windows(&self) -> Result<WindowList> {
        self.session()?.windows()
    }

    fn type_text(&self, syms: Vec<u32>, text: &str) -> Result<()> {
        if let Some(ime) = &self.ime
            && !text.chars().any(char::is_control)
            && ime.commit(text)?
        {
            debug!("typed {} characters through the input method", syms.len());
            return Ok(());
        }
        debug!("typing {} characters on the virtual keyboard", syms.len());
        self.run(&[Step::Text(syms)])
    }
}

/// The screen as it changes, from screencopy with damage: labwc answers
/// a copy only after something was drawn.
struct WlWatch {
    cap: Capture,
    first: bool,
}

impl Watch for WlWatch {
    fn next(&mut self, deadline: Instant) -> Result<Option<Picture>> {
        let damage = !std::mem::take(&mut self.first);
        let deadline = if damage {
            deadline
        } else {
            deadline.max(Instant::now() + Duration::from_secs(2))
        };
        let Some(frame) = self.cap.grab(damage, deadline)? else {
            return Ok(None);
        };
        Ok(Some(Picture {
            width: frame.width,
            height: frame.height,
            rgb: frame_rgb(&frame)?,
        }))
    }
}

/// Packed RGB of a screencopy frame.
fn frame_rgb(f: &Frame) -> Result<Vec<u8>> {
    let (red_mask, blue_mask) = match f.pix_fmt {
        "bgr0" | "bgra" => (0x00ff_0000, 0x0000_00ff),
        "rgb0" | "rgba" => (0x0000_00ff, 0x00ff_0000),
        other => bail!("cannot convert {other} pixels"),
    };
    let format = PixelFormat {
        bits_per_pixel: 32,
        msb_first: false,
        red_mask,
        green_mask: 0x0000_ff00,
        blue_mask,
    };
    agent::to_rgb(&f.data, f.width, f.height, f.width as usize * 4, format)
}

#[derive(Default)]
struct Toplevel {
    handle: Option<ZwlrForeignToplevelHandleV1>,
    title: String,
    app_id: String,
    activated: bool,
}

#[derive(Default)]
struct State {
    mode: Option<(u32, u32)>,
    capabilities: Option<wl_seat::Capability>,
    toplevels: Vec<Toplevel>,
}

struct Session {
    _conn: Connection,
    queue: EventQueue<State>,
    qh: QueueHandle<State>,
    globals: GlobalList,
    seat: wl_seat::WlSeat,
    output: wl_output::WlOutput,
    state: State,
}

impl Session {
    fn connect(socket: &std::path::Path) -> Result<Self> {
        let stream = UnixStream::connect(socket)
            .with_context(|| format!("cannot connect to labwc at {}", socket.display()))?;
        let conn = Connection::from_socket(stream)?;
        let (globals, queue) = registry_queue_init::<State>(&conn)?;
        let qh = queue.handle();
        let seat = globals.bind(&qh, 1..=7, ()).context("labwc has no seat")?;
        let output = globals
            .bind(&qh, 1..=4, ())
            .context("labwc has no output")?;
        let mut s = Self {
            _conn: conn,
            queue,
            qh,
            globals,
            seat,
            output,
            state: State::default(),
        };
        s.roundtrip()?;
        Ok(s)
    }

    fn roundtrip(&mut self) -> Result<()> {
        self.queue.roundtrip(&mut self.state)?;
        Ok(())
    }

    /// After adding a device: if the seat lacked its capability, wait
    /// until programs had time to bind it.
    fn settle(&mut self, cap: wl_seat::Capability) -> Result<()> {
        if self.state.capabilities.is_some_and(|c| c.contains(cap)) {
            return Ok(());
        }
        self.roundtrip()?;
        std::thread::sleep(CAPABILITY_SETTLE);
        self.roundtrip()
    }

    fn size(&self) -> Result<(u32, u32)> {
        self.state
            .mode
            .context("labwc did not tell the output size")
    }

    fn windows(mut self) -> Result<WindowList> {
        let manager: ZwlrForeignToplevelManagerV1 = self
            .globals
            .bind(&self.qh, 1..=3, ())
            .context("labwc offers no zwlr_foreign_toplevel_manager_v1")?;
        // The first roundtrip announces the windows, the second delivers
        // their title, app ID and state.
        self.roundtrip()?;
        self.roundtrip()?;
        manager.stop();
        let mut list = WindowList {
            active: None,
            windows: Vec::new(),
        };
        for (i, t) in std::mem::take(&mut self.state.toplevels)
            .into_iter()
            .enumerate()
        {
            let Some(handle) = t.handle else { continue };
            handle.destroy();
            let id = u32::try_from(i + 1)?;
            if t.activated {
                list.active = Some(id);
            }
            list.windows.push(Window {
                id,
                title: t.title,
                class: t.app_id,
                x: None,
                y: None,
                width: None,
                height: None,
            });
        }
        self.roundtrip()?;
        Ok(list)
    }
}

/// Performs steps through a virtual pointer and a virtual keyboard, both
/// created when first needed.
struct Input<'a> {
    s: &'a mut Session,
    size: (u32, u32),
    start: Instant,
    pointer: Option<ZwlrVirtualPointerV1>,
    keyboard: Option<ZwpVirtualKeyboardV1>,
    page: Option<Page>,
    /// Keysyms in the order they are pressed, for building keymaps ahead.
    keys: Vec<u32>,
    next: usize,
    /// Keymap file of the current page, kept open until the next one.
    _keymap: Option<File>,
    /// Modifier bits held down.
    mods: u32,
}

impl<'a> Input<'a> {
    fn new(s: &'a mut Session, size: (u32, u32), steps: &[Step]) -> Self {
        let keys = steps
            .iter()
            .flat_map(|st| match st {
                Step::Chord(k) | Step::Text(k) => k.clone(),
                _ => Vec::new(),
            })
            .collect();
        Self {
            s,
            size,
            start: Instant::now(),
            pointer: None,
            keyboard: None,
            page: None,
            keys,
            next: 0,
            _keymap: None,
            mods: 0,
        }
    }

    fn time(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }

    fn pointer(&mut self) -> Result<ZwlrVirtualPointerV1> {
        if let Some(p) = &self.pointer {
            return Ok(p.clone());
        }
        let manager: ZwlrVirtualPointerManagerV1 = self
            .s
            .globals
            .bind(&self.s.qh, 1..=2, ())
            .context("labwc offers no zwlr_virtual_pointer_manager_v1")?;
        let p = if manager.version() >= 2 {
            manager.create_virtual_pointer_with_output(
                Some(&self.s.seat),
                Some(&self.s.output),
                &self.s.qh,
                (),
            )
        } else {
            manager.create_virtual_pointer(Some(&self.s.seat), &self.s.qh, ())
        };
        self.pointer = Some(p.clone());
        self.s.settle(wl_seat::Capability::Pointer)?;
        Ok(p)
    }

    fn keyboard(&mut self) -> Result<ZwpVirtualKeyboardV1> {
        if let Some(k) = &self.keyboard {
            return Ok(k.clone());
        }
        let manager: ZwpVirtualKeyboardManagerV1 = self
            .s
            .globals
            .bind(&self.s.qh, 1..=1, ())
            .context("labwc offers no zwp_virtual_keyboard_manager_v1")?;
        let k = manager.create_virtual_keyboard(&self.s.seat, &self.s.qh, ());
        self.keyboard = Some(k.clone());
        self.s.settle(wl_seat::Capability::Keyboard)?;
        Ok(k)
    }

    /// The evdev code of the next keysym, uploading a new keymap when the
    /// current one does not hold it.
    fn code(&mut self, sym: u32) -> Result<u32> {
        let at = self.next;
        self.next += 1;
        if let Some(c) = self.page.as_ref().and_then(|p| p.code(sym)) {
            return Ok(c);
        }
        let rest = self.keys.get(at..).unwrap_or_default();
        let (page, _) = Page::build(if rest.first() == Some(&sym) {
            rest
        } else {
            std::slice::from_ref(&sym)
        });
        let code = page.code(sym).context("keysym does not fit a keymap")?;
        let text = page.keymap();
        let fd =
            nix::sys::memfd::memfd_create(c"vncd-keymap", nix::sys::memfd::MFdFlags::MFD_CLOEXEC)?;
        let mut file = File::from(fd);
        file.write_all(text.as_bytes())?;
        self.keyboard()?
            .keymap(XKB_V1, file.as_fd(), u32::try_from(text.len())?);
        self._keymap = Some(file);
        self.page = Some(page);
        Ok(code)
    }

    /// Press or release `sym` on `code`. wlroots does not derive the
    /// modifier state of a virtual keyboard from its keys, so modifier keys
    /// also send it.
    fn key(&mut self, sym: u32, code: u32, press: bool) -> Result<()> {
        let t = self.time();
        let k = self.keyboard()?;
        k.key(t, code, u32::from(press));
        let bit = wlkeys::modifier_mask(sym);
        if bit != 0 {
            if press {
                self.mods |= bit;
            } else {
                self.mods &= !bit;
            }
            k.modifiers(self.mods, 0, 0, 0);
        }
        Ok(())
    }

    fn step(&mut self, step: &Step) -> Result<()> {
        match step {
            Step::Motion(x, y) => {
                let p = self.pointer()?;
                let (w, h) = self.size;
                p.motion_absolute(self.time(), *x as u32, *y as u32, w, h);
                p.frame();
            }
            Step::Button(b, press) => self.button(*b, *press)?,
            Step::Chord(syms) => {
                let mut pressed = Vec::new();
                for &sym in syms {
                    let code = self.code(sym)?;
                    self.key(sym, code, true)?;
                    pressed.push((sym, code));
                }
                for (sym, code) in pressed.into_iter().rev() {
                    self.key(sym, code, false)?;
                }
                self.s.roundtrip()?;
            }
            Step::Text(syms) => {
                for &sym in syms {
                    let code = self.code(sym)?;
                    self.key(sym, code, true)?;
                    self.key(sym, code, false)?;
                    self.s.roundtrip()?;
                }
            }
            Step::Sleep(d) => {
                self.s.roundtrip()?;
                std::thread::sleep(*d);
            }
        }
        Ok(())
    }

    /// X button numbers: 1-3 are buttons, 4/5 scroll up/down and 6/7
    /// left/right, one click per press.
    fn button(&mut self, b: u8, press: bool) -> Result<()> {
        let p = self.pointer()?;
        let t = self.time();
        let code = match b {
            1 => BTN_LEFT,
            2 => BTN_MIDDLE,
            3 => BTN_RIGHT,
            4..=7 => {
                if press {
                    let axis = if b <= 5 {
                        Axis::VerticalScroll
                    } else {
                        Axis::HorizontalScroll
                    };
                    let n = if b.is_multiple_of(2) { -1 } else { 1 };
                    p.axis_source(AxisSource::Wheel);
                    p.axis_discrete(t, axis, WHEEL_STEP * f64::from(n), n);
                    p.frame();
                }
                return Ok(());
            }
            _ => bail!("unknown button {b}"),
        };
        let state = if press {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        };
        p.button(t, code, state);
        p.frame();
        Ok(())
    }

    /// Let labwc handle every request, then remove the devices.
    fn close(mut self) -> Result<()> {
        self.s.roundtrip()?;
        if let Some(p) = self.pointer.take() {
            p.destroy();
        }
        if let Some(k) = self.keyboard.take() {
            k.destroy();
        }
        self.s.roundtrip()
    }
}

impl Dispatch<wl_output::WlOutput, ()> for State {
    fn event(
        st: &mut Self,
        _: &wl_output::WlOutput,
        ev: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Mode {
            flags: WEnum::Value(flags),
            width,
            height,
            ..
        } = ev
            && flags.contains(wl_output::Mode::Current)
        {
            st.mode = Some((width.max(0) as u32, height.max(0) as u32));
        }
    }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for State {
    fn event(
        st: &mut Self,
        _: &ZwlrForeignToplevelManagerV1,
        ev: zwlr_foreign_toplevel_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_foreign_toplevel_manager_v1::Event::Toplevel { toplevel } = ev {
            st.toplevels.push(Toplevel {
                handle: Some(toplevel),
                ..Toplevel::default()
            });
        }
    }

    event_created_child!(State, ZwlrForeignToplevelManagerV1, [
        zwlr_foreign_toplevel_manager_v1::EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for State {
    fn event(
        st: &mut Self,
        handle: &ZwlrForeignToplevelHandleV1,
        ev: zwlr_foreign_toplevel_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwlr_foreign_toplevel_handle_v1::Event;
        let Some(t) = st
            .toplevels
            .iter_mut()
            .find(|t| t.handle.as_ref() == Some(handle))
        else {
            return;
        };
        match ev {
            Event::Title { title } => t.title = title,
            Event::AppId { app_id } => t.app_id = app_id,
            Event::State { state } => {
                let activated = zwlr_foreign_toplevel_handle_v1::State::Activated as u32;
                t.activated = state
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|c| u32::from_ne_bytes(*c) == activated);
            }
            Event::Closed => {
                handle.destroy();
                t.handle = None;
            }
            _ => {}
        }
    }
}

macro_rules! ignore_events {
    ($($t:ty),*) => {$(
        impl Dispatch<$t, ()> for State {
            fn event(_: &mut Self, _: &$t, _: <$t as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(
        st: &mut Self,
        _: &wl_seat::WlSeat,
        ev: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(c),
        } = ev
        {
            st.capabilities = Some(c);
        }
    }
}

ignore_events!(
    ZwlrVirtualPointerManagerV1,
    ZwlrVirtualPointerV1,
    ZwpVirtualKeyboardManagerV1,
    ZwpVirtualKeyboardV1
);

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

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(pix_fmt: &'static str, px: [u8; 4]) -> Frame {
        Frame {
            width: 1,
            height: 1,
            pix_fmt,
            data: px.to_vec(),
        }
    }

    #[test]
    fn converts_screencopy_pixels() {
        // Xrgb8888 is B, G, R, X in memory.
        assert_eq!(frame_rgb(&frame("bgr0", [1, 2, 3, 0])).unwrap(), [3, 2, 1]);
        assert_eq!(frame_rgb(&frame("rgba", [1, 2, 3, 9])).unwrap(), [1, 2, 3]);
        assert!(frame_rgb(&frame("yuv420p", [0; 4])).is_err());
    }
}
