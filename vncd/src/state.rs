//! Shared runtime state behind the HTTP API.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::watch;
use tracing::{info, warn};

use crate::activity::{Activity, AgentAction};
use crate::agent::{Action, Agent};
use crate::clipboard::ClipboardHub;
use crate::config::{Config, DISPLAY, Resolution};
use crate::control::{Control, Mode, NoRecording, Recording};
use crate::procs;
use crate::programs;
use crate::supervisor::Supervisor;
use crate::webrtc::WebRtc;
use crate::wlrandr;

use crate::xrandr;

/// Abstraction over process control so the HTTP layer can be tested
/// without X.
pub trait Desktop: Send + Sync + 'static {
    fn healthy(&self) -> bool;
    /// Restart the X group at `res`.
    fn restart(&self, res: Resolution) -> futures_util::future::BoxFuture<'_, ()>;
    /// Change the size of the running X screen, keeping the session.
    fn resize(&self, res: Resolution) -> futures_util::future::BoxFuture<'_, anyhow::Result<()>>;
}

pub struct SupervisedDesktop {
    pub cfg: Config,
    pub sup: Arc<Supervisor>,
    pub password_file: Option<PathBuf>,
    /// The remote desktop session in GNOME on Wayland.
    pub gnome: Option<Arc<crate::gnome::Gnome>>,
}

impl Desktop for SupervisedDesktop {
    fn healthy(&self) -> bool {
        self.sup.healthy()
    }

    fn restart(&self, res: Resolution) -> futures_util::future::BoxFuture<'_, ()> {
        Box::pin(async move {
            let specs = programs::x_group(&self.cfg, res, self.password_file.as_deref());
            self.sup.restart_x_group(specs).await;
            // labwc's headless output always starts at 1280x720.
            if self.cfg.desktop.is_wayland()
                && let Err(e) = self.resize(res).await
            {
                warn!("cannot set the screen to {res}: {e:#}");
            }
        })
    }

    fn resize(&self, res: Resolution) -> futures_util::future::BoxFuture<'_, anyhow::Result<()>> {
        match (&self.gnome, self.cfg.desktop.is_wayland()) {
            (Some(g), _) => Box::pin(g.resize(res)),
            (None, true) => Box::pin(resize_wayland(&self.cfg, res)),
            (None, false) => Box::pin(resize_live(res)),
        }
    }
}

async fn wlr_randr(cfg: &Config, args: &[String]) -> anyhow::Result<String> {
    let mut cmd = Command::new("wlr-randr");
    cmd.args(args)
        .env("XDG_RUNTIME_DIR", cfg.runtime_dir())
        .env("WAYLAND_DISPLAY", programs::WAYLAND_DISPLAY);
    let (code, out) = procs::output(&mut cmd, XRANDR_TIMEOUT).await?;
    if code != 0 {
        anyhow::bail!("wlr-randr {} exited with {code}", args.join(" "));
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

async fn query_output(cfg: &Config) -> anyhow::Result<wlrandr::Output> {
    let text = wlr_randr(cfg, &["--json".to_string()]).await?;
    wlrandr::parse(&text).ok_or_else(|| anyhow::anyhow!("cannot parse wlr-randr output: {text}"))
}

/// labwc applies a custom mode at once and keeps it; no retry is needed.
async fn resize_wayland(cfg: &Config, res: Resolution) -> anyhow::Result<()> {
    let output = query_output(cfg).await?;
    wlr_randr(cfg, &wlrandr::plan(&output, res)).await?;
    match query_output(cfg).await?.current {
        Some(now) if now == res => Ok(()),
        now => anyhow::bail!("the screen is {now:?} after resizing to {res}"),
    }
}

/// How often a resize is applied before `vncd` gives up, and how long the
/// screen must keep the new size: GNOME's mutter sometimes puts the output
/// back to its preferred mode right after a RANDR change from outside.
const RESIZE_TRIES: u32 = 3;
const RESIZE_SETTLE: Duration = Duration::from_millis(1500);
const XRANDR_TIMEOUT: Duration = Duration::from_secs(5);

async fn xrandr(args: &[String]) -> anyhow::Result<String> {
    let mut cmd = Command::new("xrandr");
    cmd.args(args).env("DISPLAY", DISPLAY);
    let (code, out) = procs::output(&mut cmd, XRANDR_TIMEOUT).await?;
    if code != 0 {
        anyhow::bail!("xrandr {} exited with {code}", args.join(" "));
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

async fn query_screen() -> anyhow::Result<xrandr::Screen> {
    let text = xrandr(&[]).await?;
    xrandr::parse(&text).ok_or_else(|| anyhow::anyhow!("cannot parse xrandr output: {text}"))
}

async fn resize_live(res: Resolution) -> anyhow::Result<()> {
    for attempt in 1..=RESIZE_TRIES {
        let screen = query_screen().await?;
        for args in xrandr::plan(&screen, res) {
            xrandr(&args).await?;
        }
        tokio::time::sleep(RESIZE_SETTLE).await;
        let now = query_screen().await?.current;
        if now == res {
            return Ok(());
        }
        warn!("screen is {now} after resizing to {res} (try {attempt}/{RESIZE_TRIES})");
    }
    anyhow::bail!("the screen did not keep the size {res}")
}

pub struct AppState {
    pub cfg: Config,
    pub desktop: Arc<dyn Desktop>,
    /// Clipboard text shared by `/api/clipboard` and the X bridge.
    pub clipboard: Arc<ClipboardHub>,
    /// Screenshots and input for the agent API.
    pub agent: Arc<dyn Agent>,
    /// The WebRTC socket, in the labwc flavor when its port could be bound.
    webrtc: std::sync::OnceLock<Arc<WebRtc>>,
    event: watch::Sender<u64>,
    resolution: Mutex<Resolution>,
    size_changed_count: AtomicU32,
    health: AtomicBool,
    /// labwc came back after a restart and needs its size again.
    size_lost: AtomicBool,
    restart_lock: tokio::sync::Mutex<()>,
    /// When `/websockify` last forwarded bytes from a VNC client.
    vnc_input: Mutex<Option<tokio::time::Instant>>,
    /// The agents' last action.
    activity: Activity,
    /// Who controls the desktop; `person` is the pause.
    control: Control,
    /// Told about every change of control; reports whether it records.
    recording: Arc<dyn Recording>,
}

#[derive(Debug, serde::Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StateConfig {
    pub fixed_resolution: bool,
    pub size_changed_count: u32,
    /// The Wayland desktops stream over WebRTC (`/api/webrtc`).
    pub webrtc_available: bool,
    /// A web password guards the page, so the dock offers to log out.
    pub web_password: bool,
    /// `TOP_BAR`: the top bar's items, unless the page URL names them.
    pub top_bar: Option<String>,
}

#[derive(Debug, serde::Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StateData {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub config: StateConfig,
    /// Who controls the desktop.
    pub control: Mode,
    /// The agents are paused: the control mode is `person`.
    pub agent_paused: bool,
    /// Agent input is being recorded.
    pub recording: bool,
    pub agent_action: Option<AgentAction>,
}

pub enum ResetOutcome {
    Ready,
    NotReady,
}

impl AppState {
    #[cfg(test)]
    pub fn new(cfg: Config, desktop: Arc<dyn Desktop>) -> Arc<Self> {
        Self::with_agent(cfg, desktop, Arc::new(crate::xagent::XAgent::default()))
    }

    #[cfg(test)]
    pub fn with_agent(cfg: Config, desktop: Arc<dyn Desktop>, agent: Arc<dyn Agent>) -> Arc<Self> {
        Self::with_parts(cfg, desktop, agent, ClipboardHub::new())
    }

    pub fn with_parts(
        cfg: Config,
        desktop: Arc<dyn Desktop>,
        agent: Arc<dyn Agent>,
        clipboard: Arc<ClipboardHub>,
    ) -> Arc<Self> {
        let (event, _) = watch::channel(0);
        let cfg_control = cfg.control;
        Arc::new(Self {
            resolution: Mutex::new(cfg.initial_resolution()),
            cfg,
            desktop,
            clipboard,
            agent,
            webrtc: std::sync::OnceLock::new(),
            event,
            size_changed_count: AtomicU32::new(0),
            health: AtomicBool::new(false),
            size_lost: AtomicBool::new(false),
            restart_lock: tokio::sync::Mutex::new(()),
            vnc_input: Mutex::new(None),
            activity: Activity::default(),
            control: Control::new(cfg_control),
            recording: Arc::new(NoRecording),
        })
    }

    pub fn note_vnc_input(&self) {
        *self.vnc_input.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(tokio::time::Instant::now());
    }

    /// Wait until `gap` has passed since the last VNC client bytes.
    pub async fn vnc_quiet(&self, gap: Duration) {
        loop {
            let last = *self.vnc_input.lock().unwrap_or_else(|e| e.into_inner());
            match last {
                Some(t) if t.elapsed() < gap => tokio::time::sleep_until(t + gap).await,
                _ => return,
            }
        }
    }

    pub fn set_webrtc(&self, w: Arc<WebRtc>) {
        let _ = self.webrtc.set(w);
    }

    pub fn webrtc(&self) -> Option<Arc<WebRtc>> {
        self.webrtc.get().cloned()
    }

    pub fn event_id(&self) -> u64 {
        *self.event.borrow()
    }

    pub fn notify(&self) {
        self.event.send_modify(|id| *id += 1);
    }

    /// Wait until the event id moves past `id`, at most `timeout`.
    /// Returns immediately when the caller is already behind.
    pub async fn wait(&self, id: i64, timeout: Duration) {
        let mut rx = self.event.subscribe();
        let current = *rx.borrow_and_update() as i64;
        if id < current {
            return;
        }
        let _ = tokio::time::timeout(timeout, rx.changed()).await;
    }

    /// Recompute health and notify waiters when it changed.
    pub fn refresh_health(&self) -> bool {
        let now = self.desktop.healthy();
        if self.health.swap(now, Ordering::SeqCst) != now {
            info!("health changed to {now}");
            if now && self.cfg.desktop.is_wayland() {
                self.size_lost.store(true, Ordering::SeqCst);
            }
            self.notify();
        }
        now
    }

    /// One health check. labwc's headless output starts at 1280x720 whenever
    /// the supervisor restarts labwc, so a Wayland desktop that is healthy
    /// again gets its size back. A reset in progress sets the size itself.
    pub async fn health_tick(&self) {
        self.refresh_health();
        if !self.size_lost.load(Ordering::SeqCst) {
            return;
        }
        let Ok(_guard) = self.restart_lock.try_lock() else {
            return;
        };
        self.size_lost.store(false, Ordering::SeqCst);
        let res = *self.resolution.lock().unwrap();
        if let Err(e) = self.desktop.resize(res).await {
            warn!("cannot set the screen back to {res}: {e:#}");
        }
    }

    pub fn snapshot(&self) -> StateData {
        let res = *self.resolution.lock().unwrap();
        StateData {
            id: self.event_id(),
            width: res.width,
            height: res.height,
            config: StateConfig {
                fixed_resolution: self.cfg.resolution.is_some(),
                size_changed_count: self.size_changed_count.load(Ordering::SeqCst),
                webrtc_available: self.webrtc().is_some(),
                web_password: self.cfg.web_password.is_some(),
                top_bar: self.cfg.top_bar.clone(),
            },
            control: self.control.mode(),
            agent_paused: self.control.paused(),
            recording: self.recording.recording(),
            agent_action: self.activity.last(),
        }
    }

    pub async fn reset(&self, size: Option<Resolution>, wait: Duration) -> ResetOutcome {
        let _guard = self.restart_lock.lock().await;
        if let Some(res) = size {
            info!("resizing desktop to {res}");
            let live = self.desktop.resize(res).await;
            *self.resolution.lock().unwrap() = res;
            self.size_changed_count.fetch_add(1, Ordering::SeqCst);
            match live {
                Ok(()) => self.notify(),
                Err(e) => {
                    warn!("live resize failed, restarting the desktop instead: {e:#}");
                    self.restart(res).await;
                }
            }
        } else {
            self.restart(self.resolution()).await;
        }
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            if self.refresh_health() {
                return ResetOutcome::Ready;
            }
            if tokio::time::Instant::now() >= deadline {
                return ResetOutcome::NotReady;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    async fn restart(&self, res: Resolution) {
        info!("restarting desktop at {res}");
        self.desktop.restart(res).await;
        self.health.store(false, Ordering::SeqCst);
        self.notify();
    }

    pub fn reset_size_count(&self) {
        self.size_changed_count.store(0, Ordering::SeqCst);
        self.notify();
    }

    pub fn resolution(&self) -> Resolution {
        *self.resolution.lock().unwrap()
    }

    pub fn control(&self) -> Mode {
        self.control.mode()
    }

    /// Set who controls the desktop.
    pub fn set_control(&self, mode: Mode) {
        let changed = self.control.set(mode);
        self.control_changed(changed);
    }

    /// Pause (the `person` mode) or resume every agent's input.
    pub fn set_agent_paused(&self, paused: bool) {
        let changed = if paused {
            self.control.pause()
        } else {
            self.control.resume()
        };
        self.control_changed(changed);
    }

    /// The person used the desktop: in `agent` mode they take over.
    pub fn person_input(&self) {
        let changed = self.control.person_input();
        self.control_changed(changed);
    }

    fn control_changed(&self, changed: bool) {
        if changed {
            let mode = self.control.mode();
            info!("control mode is now {}", mode.as_str());
            self.recording.control_changed(mode);
            self.notify();
        }
    }
}

impl crate::mcp::InputGate for AppState {
    fn paused(&self) -> bool {
        self.control.paused()
    }

    fn acted(&self, actions: &[Action]) {
        if self.activity.record(actions) {
            self.notify();
        }
    }
}

/// Recompute health once a second for the long-polling clients.
pub fn spawn_health_monitor(state: Arc<AppState>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            tick.tick().await;
            state.health_tick().await;
        }
    });
}
