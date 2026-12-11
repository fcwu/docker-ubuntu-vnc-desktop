//! GNOME Shell on Wayland: one remote desktop session with a virtual
//! monitor, read through GStreamer, for the VNC server, WebRTC and the agent.
//!
//! The session lives on the desktop user's session bus, which lets root in
//! (`/etc/vncd/session-bus.conf`). When GNOME Shell goes away the session is
//! opened again once it is back.

pub mod agent;
pub mod mutter;
pub mod screen;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use futures_util::StreamExt;
use nix::sys::signal::Signal;
use nix::unistd::Pid;
use tokio::sync::Notify;
use tracing::{info, warn};
use zbus::zvariant::{OwnedValue, Value};

use crate::clipboard::{ClipboardHub, MAX_TEXT_BYTES, Origin};
use crate::config::{Config, Resolution};
use crate::procs::{self, Identity};
use crate::programs;
use crate::webrtc::capture::Frame;
use mutter::{
    CURSOR_EMBEDDED, ExtensionProxy, MIN_RD_VERSION, MIN_SC_VERSION, RdSessionProxy,
    RemoteDesktopProxy, ScSessionProxy, ScStreamProxy, ScreenCastProxy, TEXT_MIME,
};
use screen::{PIX_FMT, Screen};

const KEYSYM_SHIFT_L: u32 = 0xffe1;
const GST_LAUNCH: &str = "/usr/bin/gst-launch-1.0";
const PW_CLI: &str = "/usr/bin/pw-cli";
const RETRY: Duration = Duration::from_secs(1);
const STREAM_TIMEOUT: Duration = Duration::from_secs(10);
const RESIZE_TIMEOUT: Duration = Duration::from_secs(5);
/// How often the link to Xwayland's cookie is checked.
const XAUTH_CHECK: Duration = Duration::from_secs(2);
/// Mutter's name for Xwayland's cookie file in the runtime directory.
const XAUTH_PREFIX: &str = ".mutter-Xwaylandauth.";

#[derive(Clone)]
struct Live {
    conn: zbus::Connection,
    rd: RdSessionProxy<'static>,
    stream: String,
}

pub struct Gnome {
    cfg: Config,
    pub screen: Arc<Screen>,
    hub: Arc<ClipboardHub>,
    live: Mutex<Option<Live>>,
    size: Mutex<Resolution>,
    restart_capture: Notify,
}

impl Gnome {
    pub fn new(cfg: &Config, hub: Arc<ClipboardHub>) -> Arc<Self> {
        Arc::new(Self {
            cfg: cfg.clone(),
            screen: Arc::new(Screen::default()),
            hub,
            live: Mutex::new(None),
            size: Mutex::new(cfg.initial_resolution()),
            restart_capture: Notify::new(),
        })
    }

    /// Keep a session open for the life of the process.
    pub fn spawn(self: &Arc<Self>) {
        let me = self.clone();
        tokio::spawn(async move {
            let mut last_error = String::new();
            loop {
                match me.session().await {
                    Ok(()) => info!("gnome: remote desktop session closed"),
                    Err(e) => {
                        let msg = format!("{e:#}");
                        if msg != last_error {
                            warn!("gnome: no remote desktop session, retrying: {msg}");
                            last_error = msg;
                        }
                    }
                }
                *me.live.lock().unwrap() = None;
                me.screen.clear();
                tokio::time::sleep(RETRY).await;
            }
        });
        let cfg = self.cfg.clone();
        tokio::spawn(async move {
            loop {
                if let Err(e) = refresh_xauth_link(&cfg) {
                    warn!("gnome: cannot link Xwayland's cookie: {e:#}");
                }
                tokio::time::sleep(XAUTH_CHECK).await;
            }
        });
    }

    fn live(&self) -> Result<Live> {
        self.live
            .lock()
            .unwrap()
            .clone()
            .context("GNOME Shell is not connected yet")
    }

    async fn session(&self) -> Result<()> {
        let bus = programs::session_bus_socket(&self.cfg);
        if !bus.exists() || !programs::wayland_socket(&self.cfg).exists() {
            bail!("GNOME Shell is not running");
        }
        let conn =
            zbus::connection::Builder::address(format!("unix:path={}", bus.display()).as_str())?
                .build()
                .await
                .context("cannot connect to the session bus")?;
        let rd = RemoteDesktopProxy::new(&conn).await?;
        let sc = ScreenCastProxy::new(&conn).await?;
        let (rv, sv) = (rd.version().await?, sc.version().await?);
        if rv < MIN_RD_VERSION || sv < MIN_SC_VERSION {
            bail!(
                "Mutter's RemoteDesktop is version {rv} and ScreenCast {sv}; \
                 vncd needs {MIN_RD_VERSION} and {MIN_SC_VERSION}"
            );
        }
        let rds = RdSessionProxy::builder(&conn)
            .path(rd.create_session().await?)?
            .build()
            .await?;
        let id = rds.session_id().await?;
        let scs = ScSessionProxy::builder(&conn)
            .path(
                sc.create_session(HashMap::from([(
                    "remote-desktop-session-id",
                    Value::from(id.as_str()),
                )]))
                .await?,
            )?
            .build()
            .await?;
        let stream = scs
            .record_virtual(HashMap::from([
                ("cursor-mode", Value::U32(CURSOR_EMBEDDED)),
                ("is-platform", Value::Bool(true)),
            ]))
            .await?;
        let st = ScStreamProxy::builder(&conn)
            .path(stream.clone())?
            .build()
            .await?;
        let mut added = st.receive_pipewire_stream_added().await?;
        let mut closed = rds.receive_closed().await?;
        rds.start().await?;
        let node = tokio::time::timeout(STREAM_TIMEOUT, added.next())
            .await
            .context("GNOME Shell announced no PipeWire stream")?
            .context("the stream went away")?
            .args()?
            .node_id;
        let serial = node_serial(&self.cfg, node).await?;
        info!(
            "gnome: remote desktop session {id}, screen cast on PipeWire node {node} (serial {serial})"
        );
        if let Err(e) = rds.enable_clipboard(HashMap::new()).await {
            warn!("gnome: no clipboard: {e}");
        }
        // Mutter sets up the session's virtual keyboard on its first key and
        // drops the keys that come meanwhile; press Shift so that happens now.
        for down in [true, false] {
            rds.notify_keyboard_keysym(KEYSYM_SHIFT_L, down).await?;
        }
        *self.live.lock().unwrap() = Some(Live {
            conn,
            rd: rds.clone(),
            stream: stream.to_string(),
        });
        let clip = tokio::spawn({
            let (rd, hub) = (rds.clone(), self.hub.clone());
            async move {
                if let Err(e) = clipboard(rd, hub).await {
                    warn!("gnome: clipboard stopped: {e:#}");
                }
            }
        });

        let result = loop {
            let size = *self.size.lock().unwrap();
            let mut cap = Capture::start(&self.cfg, serial, size, self.screen.clone())?;
            tokio::select! {
                _ = closed.next() => break Ok(()),
                _ = self.restart_capture.notified() => {
                    info!("gnome: screen size {size} -> {}", self.size.lock().unwrap());
                    cap.stop();
                }
                code = &mut cap.exit => break Err(anyhow!("screen capture ended: {code:?}")),
            }
        };
        clip.abort();
        let _ = rds.stop().await;
        result
    }

    pub async fn key(&self, keysym: u32, down: bool) -> Result<()> {
        Ok(self.live()?.rd.notify_keyboard_keysym(keysym, down).await?)
    }

    pub async fn motion(&self, x: f64, y: f64) -> Result<()> {
        let l = self.live()?;
        Ok(l.rd.notify_pointer_motion_absolute(&l.stream, x, y).await?)
    }

    pub async fn button(&self, button: i32, down: bool) -> Result<()> {
        Ok(self.live()?.rd.notify_pointer_button(button, down).await?)
    }

    pub async fn axis(&self, axis: u32, steps: i32) -> Result<()> {
        Ok(self
            .live()?
            .rd
            .notify_pointer_axis_discrete(axis, steps)
            .await?)
    }

    async fn extension(&self) -> Result<ExtensionProxy<'static>> {
        let conn = self.live()?.conn;
        Ok(ExtensionProxy::new(&conn).await?)
    }

    /// Commit text to the focused program through the shell's input
    /// method. False when no program has text input focus.
    pub async fn commit_text(&self, text: &str) -> Result<bool> {
        self.extension()
            .await?
            .commit_text(text)
            .await
            .context("the vncd GNOME Shell extension did not answer")
    }

    /// The window list from the shell extension, as JSON.
    pub async fn windows_json(&self) -> Result<String> {
        self.extension()
            .await?
            .get_windows()
            .await
            .context("the vncd GNOME Shell extension did not answer")
    }

    /// Change the size of the virtual monitor: the capture restarts with
    /// the new size in its caps and the monitor follows.
    pub async fn resize(&self, res: Resolution) -> Result<()> {
        *self.size.lock().unwrap() = res;
        if self.live.lock().unwrap().is_none() {
            return Ok(());
        }
        self.restart_capture.notify_one();
        let deadline = Instant::now() + RESIZE_TIMEOUT;
        while Instant::now() < deadline {
            if self.screen.size() == Some((res.width, res.height)) {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        bail!(
            "the screen is {:?} after resizing to {res}",
            self.screen.size()
        )
    }
}

/// `gst-launch-1.0` reading the screen cast as raw BGRx frames on its
/// standard output, so each `w * h * 4` bytes are one frame.
struct Capture {
    pid: Pid,
    exit: tokio::sync::oneshot::Receiver<procs::ExitCode>,
}

impl Capture {
    fn start(cfg: &Config, serial: u64, size: Resolution, screen: Arc<Screen>) -> Result<Self> {
        let ident = Identity::lookup(&cfg.user)?;
        let mut cmd = Command::new(GST_LAUNCH);
        cmd.args(gst_args(serial, size))
            .env_clear()
            .env("XDG_RUNTIME_DIR", cfg.runtime_dir())
            .env("HOME", &cfg.home)
            .stdin(Stdio::null())
            .stdout(Stdio::piped());
        let mut sp = procs::spawn(&mut cmd, Some(&ident)).context("cannot start gst-launch-1.0")?;
        let mut out = sp.child.stdout.take().expect("stdout is piped");
        let (w, h) = (size.width, size.height);
        std::thread::spawn(move || {
            let n = (w * h * 4) as usize;
            loop {
                let mut data = vec![0u8; n];
                if out.read_exact(&mut data).is_err() {
                    return;
                }
                screen.publish(Frame {
                    width: w,
                    height: h,
                    pix_fmt: PIX_FMT,
                    data,
                });
            }
        });
        Ok(Self {
            pid: sp.pid,
            exit: sp.exit,
        })
    }

    fn stop(&mut self) {
        procs::signal_group(self.pid, Signal::SIGKILL);
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The object serial of a PipeWire node, which `target-object` matches.
/// Node IDs are reused once freed; serials are not, so after GNOME Shell
/// restarts the two differ. Waits until the node is registered.
async fn node_serial(cfg: &Config, node: u32) -> Result<u64> {
    let ident = Identity::lookup(&cfg.user)?;
    let deadline = tokio::time::Instant::now() + STREAM_TIMEOUT;
    loop {
        // vncd reaps every child as PID 1, so it goes through procs::spawn.
        let mut cmd = Command::new(PW_CLI);
        cmd.args(["info", &node.to_string()])
            .env_clear()
            .env("XDG_RUNTIME_DIR", cfg.runtime_dir())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut sp = procs::spawn(&mut cmd, Some(&ident)).context("cannot run pw-cli")?;
        let mut stdout = sp.child.stdout.take().expect("stdout is piped");
        let out = tokio::task::spawn_blocking(move || {
            let mut s = String::new();
            stdout.read_to_string(&mut s).map(|_| s)
        })
        .await??;
        let _ = sp.exit.await;
        if let Some(serial) = parse_serial(&out) {
            return Ok(serial);
        }
        if tokio::time::Instant::now() >= deadline {
            bail!("PipeWire has no node {node}");
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

pub fn parse_serial(info: &str) -> Option<u64> {
    info.lines()
        .find_map(|l| {
            l.trim_start_matches(|c: char| c == '*' || c.is_whitespace())
                .strip_prefix("object.serial = ")
        })
        .and_then(|v| v.trim_matches('"').parse().ok())
}

pub fn gst_args(serial: u64, size: Resolution) -> Vec<String> {
    let caps = format!(
        "video/x-raw,format=BGRx,width={},height={}",
        size.width, size.height
    );
    [
        "-q",
        "pipewiresrc",
        &format!("target-object={serial}"),
        "always-copy=true",
        "!",
        &caps,
        "!",
        "fdsink",
        "fd=1",
    ]
    .map(String::from)
    .to_vec()
}

/// Follow the desktop clipboard and give it the text from browsers and VNC
/// clients.
async fn clipboard(rd: RdSessionProxy<'static>, hub: Arc<ClipboardHub>) -> Result<()> {
    let mut owner = rd.receive_selection_owner_changed().await?;
    let mut transfer = rd.receive_selection_transfer().await?;
    let mut changes = hub.subscribe();
    loop {
        tokio::select! {
            Some(sig) = owner.next() => {
                let opts = sig.args()?.options;
                if let Some(mime) = offered_text(&opts) {
                    let fd: std::os::fd::OwnedFd = rd.selection_read(mime).await?.into();
                    match tokio::task::spawn_blocking(move || read_text(fd)).await? {
                        Ok(text) => {
                            hub.set(&text, Origin::Desktop);
                        }
                        Err(e) => warn!("gnome: cannot read the clipboard: {e:#}"),
                    }
                }
            }
            Some(sig) = transfer.next() => {
                let serial = sig.args()?.serial;
                let text = hub.current();
                let ok = match rd.selection_write(serial).await {
                    Ok(fd) => {
                        let fd: std::os::fd::OwnedFd = fd.into();
                        tokio::task::spawn_blocking(move || {
                            set_blocking(&fd)?;
                            std::fs::File::from(fd).write_all(text.as_bytes())
                        })
                        .await?
                        .is_ok()
                    }
                    Err(e) => {
                        warn!("gnome: clipboard transfer {serial} failed: {e}");
                        false
                    }
                };
                rd.selection_write_done(serial, ok).await?;
            }
            change = changes.recv() => match change {
                Ok(c) if c.origin != Origin::Desktop => {
                    let mimes = vec![TEXT_MIME, "text/plain", "UTF8_STRING", "STRING", "TEXT"];
                    rd.set_selection(HashMap::from([("mime-types", Value::from(mimes))])).await?;
                }
                Ok(_) => {}
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(e) => return Err(e.into()),
            },
        }
    }
}

/// The text type to read when another program took the clipboard. `None`
/// when `vncd` owns it or it holds no text.
pub fn offered_text(opts: &HashMap<String, OwnedValue>) -> Option<&'static str> {
    let ours = opts
        .get("session-is-owner")
        .and_then(|v| bool::try_from(&**v).ok())
        .unwrap_or(false);
    if ours {
        return None;
    }
    let mimes = opts
        .get("mime-types")
        .map(|v| strings(v))
        .unwrap_or_default();
    [TEXT_MIME, "text/plain"]
        .into_iter()
        .find(|m| mimes.iter().any(|o| o == m))
}

/// A string array, also when wrapped in a structure, as Mutter sends the
/// mime types: `(as)`.
fn strings(v: &Value<'_>) -> Vec<String> {
    match v {
        Value::Structure(s) => s.fields().first().map(strings).unwrap_or_default(),
        Value::Value(inner) => strings(inner),
        other => other
            .try_clone()
            .ok()
            .and_then(|v| Vec::<String>::try_from(v).ok())
            .unwrap_or_default(),
    }
}

/// Mutter hands out clipboard pipes in non-blocking mode.
fn set_blocking(fd: &std::os::fd::OwnedFd) -> std::io::Result<()> {
    use nix::fcntl::{FcntlArg, OFlag, fcntl};
    let flags = OFlag::from_bits_truncate(fcntl(fd, FcntlArg::F_GETFL)?);
    fcntl(fd, FcntlArg::F_SETFL(flags - OFlag::O_NONBLOCK))?;
    Ok(())
}

fn read_text(fd: std::os::fd::OwnedFd) -> Result<String> {
    set_blocking(&fd)?;
    let mut buf = Vec::new();
    std::fs::File::from(fd)
        .take(MAX_TEXT_BYTES as u64 + 1)
        .read_to_end(&mut buf)?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// Point [`programs::xwayland_auth_link`] at the newest Xwayland cookie.
fn refresh_xauth_link(cfg: &Config) -> Result<()> {
    let dir = cfg.runtime_dir();
    let Some(cookie) = newest_cookie(&dir)? else {
        return Ok(());
    };
    let link = programs::xwayland_auth_link(cfg);
    if std::fs::read_link(&link).ok().as_deref() == Some(cookie.as_path()) {
        return Ok(());
    }
    let tmp = link.with_extension("new");
    let _ = std::fs::remove_file(&tmp);
    std::os::unix::fs::symlink(&cookie, &tmp)?;
    std::fs::rename(&tmp, &link)?;
    info!("gnome: Xwayland cookie is {}", cookie.display());
    Ok(())
}

fn newest_cookie(dir: &Path) -> Result<Option<PathBuf>> {
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        if !e.file_name().to_string_lossy().starts_with(XAUTH_PREFIX) {
            continue;
        }
        let t = e.metadata()?.modified()?;
        if best.as_ref().is_none_or(|(b, _)| t > *b) {
            best = Some((t, e.path()));
        }
    }
    Ok(best.map(|(_, p)| p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_command() {
        let a = gst_args(
            52,
            Resolution {
                width: 1280,
                height: 800,
            },
        );
        assert_eq!(
            a.join(" "),
            "-q pipewiresrc target-object=52 always-copy=true ! \
             video/x-raw,format=BGRx,width=1280,height=800 ! fdsink fd=1"
        );
    }

    #[test]
    fn serial_from_pw_cli() {
        let info = "\tid: 49\n\tpermissions: rwxm\n\ttype: PipeWire:Interface:Node/3\n\
                    *\tproperties:\n*\t\tobject.serial = \"118\"\n\t\tnode.name = \"gnome-shell\"\n";
        assert_eq!(parse_serial(info), Some(118));
        assert_eq!(parse_serial("Error: \"unknown global 49\"\n"), None);
    }

    #[test]
    fn reads_text_others_offer() {
        let opts = |owner: bool, mimes: &[&str]| {
            HashMap::from([
                ("session-is-owner".to_string(), OwnedValue::from(owner)),
                (
                    "mime-types".to_string(),
                    OwnedValue::try_from(Value::from(mimes.to_vec())).unwrap(),
                ),
            ])
        };
        assert_eq!(
            offered_text(&opts(false, &["image/png", TEXT_MIME])),
            Some(TEXT_MIME)
        );
        assert_eq!(
            offered_text(&opts(false, &["text/plain"])),
            Some("text/plain")
        );
        assert_eq!(offered_text(&opts(true, &[TEXT_MIME])), None);
        assert_eq!(offered_text(&opts(false, &["image/png"])), None);
        assert_eq!(offered_text(&HashMap::new()), None);
        // GNOME 50 wraps the list in a structure.
        let wrapped = HashMap::from([(
            "mime-types".to_string(),
            OwnedValue::try_from(Value::from((vec!["STRING", TEXT_MIME],))).unwrap(),
        )]);
        assert_eq!(offered_text(&wrapped), Some(TEXT_MIME));
    }

    #[test]
    fn newest_cookie_wins() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(newest_cookie(d.path()).unwrap(), None);
        let old = d.path().join(".mutter-Xwaylandauth.AAAAAA");
        std::fs::write(&old, b"1").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let new = d.path().join(".mutter-Xwaylandauth.BBBBBB");
        std::fs::write(&new, b"2").unwrap();
        std::fs::write(d.path().join("other"), b"3").unwrap();
        assert_eq!(newest_cookie(d.path()).unwrap(), Some(new));
    }
}
