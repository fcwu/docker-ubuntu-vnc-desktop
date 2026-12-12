//! [`Agent`] on the X display `:1`: screenshots with `GetImage`, input
//! with XTEST and the window list from EWMH properties.
//!
//! Every call opens its own connection, so a restarted X server (after
//! `/api/reset`) needs no recovery, and calls run one at a time.

use std::os::fd::AsFd;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::Event;
use x11rb::protocol::damage::{self, ConnectionExt as _, ReportLevel};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ConnectionExt as _, ImageFormat,
    ImageOrder, KEY_PRESS_EVENT, KEY_RELEASE_EVENT, Keycode, Keysym, MOTION_NOTIFY_EVENT, Window,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;
use x11rb::{CURRENT_TIME, NONE};

use crate::agent::{
    self, Agent, Bounds, Picture, PixelFormat, Screenshot, Step, Watch, WindowList,
};
use crate::config::DISPLAY;

/// Time for clients to apply a `MappingNotify` before a borrowed keycode is
/// pressed, and before borrowed keycodes are cleared.
const REMAP_DELAY: Duration = Duration::from_millis(20);
const RESTORE_DELAY: Duration = Duration::from_millis(100);
const SHIFT: Keysym = 0xffe1;
/// How often a watch reads the screen when the X server has no DAMAGE.
const POLL_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Default)]
pub struct XAgent {
    lock: Mutex<()>,
}

impl XAgent {
    fn with_conn<T>(&self, f: impl FnOnce(&RustConnection, usize) -> Result<T>) -> Result<T> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let (conn, screen) = RustConnection::connect(Some(DISPLAY))
            .with_context(|| format!("cannot open {DISPLAY}"))?;
        f(&conn, screen)
    }
}

impl Agent for XAgent {
    fn screen_size(&self) -> Result<(u32, u32)> {
        self.with_conn(|conn, screen| {
            let root = conn.setup().roots[screen].root;
            let g = conn.get_geometry(root)?.reply()?;
            Ok((u32::from(g.width), u32::from(g.height)))
        })
    }

    fn screenshot(&self, max: Bounds) -> Result<Screenshot> {
        self.with_conn(|conn, screen| screenshot(conn, screen, max))
    }

    fn run(&self, steps: &[Step]) -> Result<()> {
        self.with_conn(|conn, screen| {
            if conn
                .extension_information(x11rb::protocol::xtest::X11_EXTENSION_NAME)?
                .is_none()
            {
                bail!("the X server has no XTEST extension");
            }
            let mut input = Input::new(conn, screen)?;
            let result = steps.iter().try_for_each(|s| input.step(s));
            // Always give the keyboard map back, even after an error.
            let restored = input.restore();
            result.and(restored)
        })
    }

    fn windows(&self) -> Result<WindowList> {
        self.with_conn(windows)
    }

    fn watch(&self) -> Result<Box<dyn Watch>> {
        Ok(Box::new(XWatch::connect()?))
    }
}

fn screenshot(conn: &RustConnection, screen: usize, max: Bounds) -> Result<Screenshot> {
    let p = picture(conn, screen)?;
    Screenshot::from_rgb(&p.rgb, p.width, p.height, max)
}

/// The screen as it changes, from DAMAGE reports on the root window, on
/// its own connection so input is not held up.
struct XWatch {
    conn: RustConnection,
    screen: usize,
    /// `None` without DAMAGE: read the screen every [`POLL_INTERVAL`].
    damage: Option<damage::Damage>,
    first: bool,
}

impl XWatch {
    fn connect() -> Result<Self> {
        let (conn, screen) = RustConnection::connect(Some(DISPLAY))
            .with_context(|| format!("cannot open {DISPLAY}"))?;
        let damage = if conn
            .extension_information(damage::X11_EXTENSION_NAME)?
            .is_some()
        {
            conn.damage_query_version(1, 1)?.reply()?;
            let d = conn.generate_id()?;
            let root = conn.setup().roots[screen].root;
            conn.damage_create(d, root, ReportLevel::NON_EMPTY)?
                .check()?;
            Some(d)
        } else {
            tracing::debug!("the X server has no DAMAGE, polling the screen");
            None
        };
        Ok(Self {
            conn,
            screen,
            damage,
            first: true,
        })
    }

    /// Wait for a damage report until `deadline`.
    fn damaged(&self, deadline: Instant) -> Result<bool> {
        loop {
            while let Some(ev) = self.conn.poll_for_event()? {
                if let Event::DamageNotify(_) = ev {
                    return Ok(true);
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(false);
            }
            let ms = u16::try_from(left.as_millis().max(1)).unwrap_or(u16::MAX);
            let mut fds = [PollFd::new(self.conn.stream().as_fd(), PollFlags::POLLIN)];
            poll(&mut fds, PollTimeout::from(ms))?;
        }
    }
}

impl Watch for XWatch {
    fn next(&mut self, deadline: Instant) -> Result<Option<Picture>> {
        if !std::mem::take(&mut self.first) {
            match self.damage {
                Some(d) => {
                    if !self.damaged(deadline)? {
                        return Ok(None);
                    }
                    // Take the reports so far, so the next one means new
                    // drawing.
                    self.conn.damage_subtract(d, NONE, NONE)?;
                    while self.conn.poll_for_event()?.is_some() {}
                }
                None => {
                    let next = Instant::now() + POLL_INTERVAL;
                    if next > deadline {
                        std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
                        return Ok(None);
                    }
                    std::thread::sleep(POLL_INTERVAL);
                }
            }
        }
        picture(&self.conn, self.screen).map(Some)
    }
}

/// The whole screen as RGB.
fn picture(conn: &RustConnection, screen: usize) -> Result<Picture> {
    let setup = conn.setup();
    let s = &setup.roots[screen];
    let g = conn.get_geometry(s.root)?.reply()?;
    let (w, h) = (u32::from(g.width), u32::from(g.height));
    let img = conn
        .get_image(ImageFormat::Z_PIXMAP, s.root, 0, 0, g.width, g.height, !0)?
        .reply()
        .context("GetImage failed")?;
    let visual = s
        .allowed_depths
        .iter()
        .flat_map(|d| &d.visuals)
        .find(|v| v.visual_id == img.visual)
        .context("unknown visual of the root window")?;
    let bpp = setup
        .pixmap_formats
        .iter()
        .find(|f| f.depth == img.depth)
        .map(|f| f.bits_per_pixel)
        .with_context(|| format!("no pixmap format for depth {}", img.depth))?;
    let format = PixelFormat {
        bits_per_pixel: bpp,
        msb_first: setup.image_byte_order == ImageOrder::MSB_FIRST,
        red_mask: visual.red_mask,
        green_mask: visual.green_mask,
        blue_mask: visual.blue_mask,
    };
    let stride = img.data.len() / usize::from(g.height.max(1));
    let rgb = agent::to_rgb(&img.data, w, h, stride, format)?;
    Ok(Picture {
        width: w,
        height: h,
        rgb,
    })
}

/// Input through XTEST, with keycodes borrowed for keysyms that are not
/// on the keyboard.
struct Input<'a> {
    conn: &'a RustConnection,
    root: Window,
    min_keycode: Keycode,
    per_keycode: u8,
    /// Keysyms of every keycode from `min_keycode`, `per_keycode` each.
    map: Vec<Keysym>,
    /// Keycodes without symbols that can be borrowed.
    spare: Vec<Keycode>,
    /// Borrowed keycodes with their current keysym, in borrow order.
    borrowed: Vec<(Keycode, Keysym)>,
    next_spare: usize,
}

impl<'a> Input<'a> {
    fn new(conn: &'a RustConnection, screen: usize) -> Result<Self> {
        let setup = conn.setup();
        let (min, max) = (setup.min_keycode, setup.max_keycode);
        let m = conn
            .get_keyboard_mapping(min, max - min + 1)?
            .reply()
            .context("GetKeyboardMapping failed")?;
        let per = m.keysyms_per_keycode;
        let spare = (min..=max)
            .rev()
            .filter(|&kc| {
                let i = usize::from(kc - min) * usize::from(per);
                m.keysyms[i..i + usize::from(per)].iter().all(|&s| s == 0)
            })
            .collect();
        Ok(Self {
            conn,
            root: setup.roots[screen].root,
            min_keycode: min,
            per_keycode: per,
            map: m.keysyms,
            spare,
            borrowed: Vec::new(),
            next_spare: 0,
        })
    }

    fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) -> Result<()> {
        self.conn
            .xtest_fake_input(kind, detail, CURRENT_TIME, self.root, x, y, 0)?;
        Ok(())
    }

    /// Wait until the server has handled everything sent so far.
    fn sync(&self) -> Result<()> {
        self.conn.get_input_focus()?.reply()?;
        Ok(())
    }

    /// Keycode on the keyboard that produces `sym`, and whether it needs
    /// Shift.
    fn lookup(&self, sym: Keysym) -> Option<(Keycode, bool)> {
        let per = usize::from(self.per_keycode);
        self.map.chunks(per).enumerate().find_map(|(i, syms)| {
            let kc = self.min_keycode + i as u8;
            if syms.first() == Some(&sym) {
                Some((kc, false))
            } else if per > 1 && syms[1] == sym {
                Some((kc, true))
            } else {
                None
            }
        })
    }

    fn set_mapping(&self, kc: Keycode, sym: Keysym) -> Result<()> {
        let syms = vec![sym; usize::from(self.per_keycode)];
        self.conn
            .change_keyboard_mapping(1, kc, self.per_keycode, &syms)?;
        self.sync()
    }

    /// Bind a spare keycode to `sym`.
    fn borrow(&mut self, sym: Keysym) -> Result<Keycode> {
        if let Some(&(kc, _)) = self.borrowed.iter().find(|(_, s)| *s == sym) {
            return Ok(kc);
        }
        if self.spare.is_empty() {
            bail!("no free keycode to type keysym 0x{sym:x}");
        }
        let kc = self.spare[self.next_spare % self.spare.len()];
        self.next_spare += 1;
        if let Some(entry) = self.borrowed.iter_mut().find(|(k, _)| *k == kc) {
            // Reusing a keycode: let clients finish with its old symbol.
            std::thread::sleep(RESTORE_DELAY);
            entry.1 = sym;
        } else {
            self.borrowed.push((kc, sym));
        }
        self.set_mapping(kc, sym)?;
        std::thread::sleep(REMAP_DELAY);
        Ok(kc)
    }

    /// Keycode for `sym` and whether Shift has to be held.
    fn keycode(&mut self, sym: Keysym) -> Result<(Keycode, bool)> {
        match self.lookup(sym) {
            Some(k) => Ok(k),
            // Borrowed keycodes have `sym` in every column.
            None => Ok((self.borrow(sym)?, false)),
        }
    }

    fn key(&self, kc: Keycode, press: bool) -> Result<()> {
        let kind = if press {
            KEY_PRESS_EVENT
        } else {
            KEY_RELEASE_EVENT
        };
        self.fake(kind, kc, 0, 0)
    }

    fn step(&mut self, step: &Step) -> Result<()> {
        match step {
            Step::Motion(x, y) => self.fake(MOTION_NOTIFY_EVENT, 0, *x, *y)?,
            Step::Button(b, press) => {
                let kind = if *press {
                    BUTTON_PRESS_EVENT
                } else {
                    BUTTON_RELEASE_EVENT
                };
                self.fake(kind, *b, 0, 0)?;
            }
            Step::Chord(syms) => {
                let mut pressed = Vec::new();
                for &sym in syms {
                    let (kc, shift) = self.keycode(sym)?;
                    if shift && !syms.contains(&SHIFT) {
                        let (skc, _) = self.keycode(SHIFT)?;
                        self.key(skc, true)?;
                        pressed.push(skc);
                    }
                    self.key(kc, true)?;
                    pressed.push(kc);
                }
                for kc in pressed.into_iter().rev() {
                    self.key(kc, false)?;
                }
            }
            Step::Text(syms) => {
                for &sym in syms {
                    let (kc, shift) = self.keycode(sym)?;
                    let skc = if shift {
                        Some(self.keycode(SHIFT)?.0)
                    } else {
                        None
                    };
                    if let Some(s) = skc {
                        self.key(s, true)?;
                    }
                    self.key(kc, true)?;
                    self.key(kc, false)?;
                    if let Some(s) = skc {
                        self.key(s, false)?;
                    }
                    self.sync()?;
                }
            }
            Step::Sleep(d) => {
                self.sync()?;
                std::thread::sleep(*d);
            }
        }
        self.conn.flush()?;
        Ok(())
    }

    /// Clear every borrowed keycode.
    fn restore(&mut self) -> Result<()> {
        if self.borrowed.is_empty() {
            return Ok(());
        }
        self.sync()?;
        std::thread::sleep(RESTORE_DELAY);
        for (kc, _) in std::mem::take(&mut self.borrowed) {
            self.set_mapping(kc, 0)?;
        }
        Ok(())
    }
}

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_CLIENT_LIST,
        _NET_ACTIVE_WINDOW,
        _NET_WM_NAME,
        UTF8_STRING,
    }
}

fn windows(conn: &RustConnection, screen: usize) -> Result<WindowList> {
    let root = conn.setup().roots[screen].root;
    let atoms = Atoms::new(conn)?.reply()?;
    let list = |w: Window, prop: Atom| -> Result<Vec<u32>> {
        let r = conn
            .get_property(false, w, prop, AtomEnum::WINDOW, 0, 4096)?
            .reply()?;
        Ok(r.value32().map(|v| v.collect()).unwrap_or_default())
    };
    let text = |w: Window, prop: Atom, ty: Atom| -> Result<Vec<u8>> {
        let r = conn.get_property(false, w, prop, ty, 0, 1024)?.reply()?;
        Ok(r.value)
    };
    let active = list(root, atoms._NET_ACTIVE_WINDOW)?
        .first()
        .copied()
        .filter(|&w| w != NONE);
    let mut windows = Vec::new();
    for id in list(root, atoms._NET_CLIENT_LIST)? {
        // A window can disappear while we read it.
        let Ok(geo) = conn.get_geometry(id)?.reply() else {
            continue;
        };
        let Ok(pos) = conn.translate_coordinates(id, root, 0, 0)?.reply() else {
            continue;
        };
        let mut title = text(id, atoms._NET_WM_NAME, atoms.UTF8_STRING)?;
        let latin1 = title.is_empty();
        if latin1 {
            title = text(id, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into())?;
        }
        let title = if latin1 {
            title.iter().map(|&b| char::from(b)).collect()
        } else {
            String::from_utf8_lossy(&title).into_owned()
        };
        // WM_CLASS is "instance\0class\0".
        let class = text(id, AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into())?;
        let class = class
            .split(|&b| b == 0)
            .filter(|s| !s.is_empty())
            .nth(1)
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .unwrap_or_default();
        windows.push(agent::Window {
            id,
            title,
            class,
            x: Some(i32::from(pos.dst_x)),
            y: Some(i32::from(pos.dst_y)),
            width: Some(u32::from(geo.width)),
            height: Some(u32::from(geo.height)),
        });
    }
    Ok(WindowList { active, windows })
}

/// Against a real X server on `:1`, e.g. `Xvfb :1 -screen 0 1280x800x24`:
/// `cargo test -- --ignored --test-threads=1`.
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use x11rb::protocol::Event;
    use x11rb::protocol::xproto::{CreateWindowAux, EventMask, InputFocus, PropMode, WindowClass};
    use x11rb::wrapper::ConnectionExt as _;

    fn keymap(conn: &RustConnection) -> (u8, u8, Vec<u32>) {
        let s = conn.setup();
        let m = conn
            .get_keyboard_mapping(s.min_keycode, s.max_keycode - s.min_keycode + 1)
            .unwrap()
            .reply()
            .unwrap();
        (s.min_keycode, m.keysyms_per_keycode, m.keysyms)
    }

    enum Seen {
        Key(u32),
        Button(u8, i16, i16),
    }

    /// A window that reports keysyms and clicks the way an application
    /// would see them, refreshing its keymap on `MappingNotify`.
    fn recorder() -> (mpsc::Receiver<Seen>, mpsc::Receiver<()>) {
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let (conn, screen) = RustConnection::connect(Some(DISPLAY)).unwrap();
            let s = &conn.setup().roots[screen];
            let root = s.root;
            let win = conn.generate_id().unwrap();
            conn.create_window(
                x11rb::COPY_DEPTH_FROM_PARENT,
                win,
                root,
                0,
                0,
                400,
                300,
                0,
                WindowClass::INPUT_OUTPUT,
                0,
                &CreateWindowAux::new()
                    .background_pixel(0xff0000)
                    .event_mask(EventMask::KEY_PRESS | EventMask::BUTTON_PRESS),
            )
            .unwrap();
            conn.map_window(win).unwrap();
            let atoms = Atoms::new(&conn).unwrap().reply().unwrap();
            conn.change_property8(
                PropMode::REPLACE,
                win,
                atoms._NET_WM_NAME,
                atoms.UTF8_STRING,
                "終端機".as_bytes(),
            )
            .unwrap();
            conn.change_property8(
                PropMode::REPLACE,
                win,
                AtomEnum::WM_CLASS,
                AtomEnum::STRING,
                b"term\0Term\0",
            )
            .unwrap();
            conn.change_property32(
                PropMode::REPLACE,
                root,
                atoms._NET_CLIENT_LIST,
                AtomEnum::WINDOW,
                &[win],
            )
            .unwrap();
            conn.change_property32(
                PropMode::REPLACE,
                root,
                atoms._NET_ACTIVE_WINDOW,
                AtomEnum::WINDOW,
                &[win],
            )
            .unwrap();
            conn.set_input_focus(InputFocus::POINTER_ROOT, win, CURRENT_TIME)
                .unwrap();
            conn.get_input_focus().unwrap().reply().unwrap();
            let mut map = keymap(&conn);
            ready_tx.send(()).unwrap();
            loop {
                let Ok(ev) = conn.wait_for_event() else {
                    return;
                };
                match ev {
                    Event::MappingNotify(_) => map = keymap(&conn),
                    Event::KeyPress(k) => {
                        let (min, per, syms) = &map;
                        let i = usize::from(k.detail - min) * usize::from(*per);
                        let col = usize::from(u16::from(k.state) & 1 == 1);
                        let mut sym = syms[i + col];
                        if sym == 0 {
                            sym = syms[i];
                        }
                        let _ = tx.send(Seen::Key(sym));
                    }
                    Event::ButtonPress(b) => {
                        let _ = tx.send(Seen::Button(b.detail, b.event_x, b.event_y));
                    }
                    _ => {}
                }
            }
        });
        (rx, ready_rx)
    }

    #[test]
    #[ignore = "needs an X server on :1"]
    fn drives_a_real_x_server() {
        let agent = XAgent::default();
        let (conn, _) = RustConnection::connect(Some(DISPLAY)).unwrap();
        let before = keymap(&conn);
        let (seen, ready) = recorder();
        ready.recv().unwrap();

        let text = "aA中文 hi!測";
        let actions = vec![
            agent::Action::Click {
                x: Some(10),
                y: Some(20),
                button: agent::Button::Left,
                count: None,
            },
            agent::Action::Type { text: text.into() },
            agent::Action::Key {
                keys: "ctrl+Return".into(),
            },
        ];
        let steps = agent::plan(&actions, agent.screen_size().unwrap()).unwrap();
        agent.run(&steps).unwrap();

        let mut got = Vec::new();
        while let Ok(s) = seen.recv_timeout(Duration::from_millis(500)) {
            got.push(s);
        }
        let Some(Seen::Button(1, 10, 20)) = got.first() else {
            panic!("expected a left click at 10,20");
        };
        let keys: Vec<u32> = got
            .iter()
            .filter_map(|s| match s {
                Seen::Key(k) => Some(*k),
                _ => None,
            })
            // Modifiers are pressed as keys of their own.
            .filter(|k| !(0xffe1..=0xffee).contains(k))
            .collect();
        let want: Vec<u32> = text
            .chars()
            .map(|c| agent::char_keysym(c).unwrap())
            .chain([0xff0d])
            .collect();
        assert_eq!(keys, want);

        // The keyboard map is back to what it was.
        assert_eq!(keymap(&conn), before);

        let shot = agent
            .screenshot(Bounds {
                max_width: Some(640),
                max_height: None,
            })
            .unwrap();
        assert_eq!(shot.width, 640);
        let mut reader = png::Decoder::new(std::io::Cursor::new(shot.png))
            .read_info()
            .unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut buf).unwrap();
        // The recorder window is red in the top-left corner.
        assert_eq!(&buf[..3], &[255, 0, 0]);

        let w = agent.windows().unwrap();
        assert_eq!(w.windows.len(), 1);
        assert_eq!(w.windows[0].title, "終端機");
        assert_eq!(w.windows[0].class, "Term");
        assert_eq!(
            (w.windows[0].width, w.windows[0].height),
            (Some(400), Some(300))
        );
        assert_eq!(w.active, Some(w.windows[0].id));
    }
}
