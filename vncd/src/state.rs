//! Shared runtime state behind the HTTP API.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::watch;
use tracing::{info, warn};

use crate::clipboard::ClipboardHub;
use crate::config::{Config, DISPLAY, Resolution};
use crate::procs;
use crate::programs;
use crate::supervisor::Supervisor;

/// Abstraction over process control so the HTTP layer can be tested
/// without X.
pub trait Desktop: Send + Sync + 'static {
    fn healthy(&self) -> bool;
    /// Restart the X group at `res`.
    fn restart(&self, res: Resolution) -> futures_util::future::BoxFuture<'_, ()>;
    /// Toggle x11vnc framebuffer updates (`true` = video mode, no fb).
    fn set_video(&self, on: bool) -> futures_util::future::BoxFuture<'_, ()>;
}

pub struct SupervisedDesktop {
    pub cfg: Config,
    pub sup: Arc<Supervisor>,
    pub password_file: Option<PathBuf>,
}

impl Desktop for SupervisedDesktop {
    fn healthy(&self) -> bool {
        self.sup.healthy()
    }

    fn restart(&self, res: Resolution) -> futures_util::future::BoxFuture<'_, ()> {
        Box::pin(async move {
            let specs = programs::x_group(&self.cfg, res, self.password_file.as_deref());
            self.sup.restart_x_group(specs).await;
        })
    }

    fn set_video(&self, on: bool) -> futures_util::future::BoxFuture<'_, ()> {
        Box::pin(async move {
            let mut cmd = Command::new("x11vnc");
            cmd.args([
                "-display",
                DISPLAY,
                "-remote",
                if on { "nofb" } else { "fb" },
            ]);
            cmd.env("DISPLAY", DISPLAY);
            if let Err(e) = procs::output(&mut cmd, Duration::from_secs(5)).await {
                warn!("failed to set x11vnc fb: {e:#}");
            }
        })
    }
}

pub struct AppState {
    pub cfg: Config,
    pub desktop: Arc<dyn Desktop>,
    /// Clipboard text shared by `/api/clipboard` and the X bridge.
    pub clipboard: Arc<ClipboardHub>,
    event: watch::Sender<u64>,
    resolution: Mutex<Resolution>,
    size_changed_count: AtomicU32,
    health: AtomicBool,
    /// Last video mode sent to x11vnc since it was (re)started.
    video: Mutex<Option<bool>>,
    restart_lock: tokio::sync::Mutex<()>,
}

#[derive(Debug, serde::Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StateConfig {
    pub fixed_resolution: bool,
    pub size_changed_count: u32,
    /// ffmpeg is installed, so `?video` can play `/api/live.flv`.
    pub video_available: bool,
}

#[derive(Debug, serde::Serialize, PartialEq)]
pub struct StateData {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub config: StateConfig,
}

pub enum ResetOutcome {
    Ready,
    NotReady,
}

impl AppState {
    pub fn new(cfg: Config, desktop: Arc<dyn Desktop>) -> Arc<Self> {
        let (event, _) = watch::channel(0);
        Arc::new(Self {
            resolution: Mutex::new(cfg.initial_resolution()),
            cfg,
            desktop,
            clipboard: ClipboardHub::new(),
            event,
            size_changed_count: AtomicU32::new(0),
            health: AtomicBool::new(false),
            video: Mutex::new(None),
            restart_lock: tokio::sync::Mutex::new(()),
        })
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
            self.notify();
        }
        now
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
                video_available: self.cfg.ffmpeg.is_some(),
            },
        }
    }

    /// Without ffmpeg there is no video stream, so x11vnc keeps sending the
    /// framebuffer even when the client asks for video mode.
    pub async fn switch_video(&self, on: bool) {
        let on = on && self.cfg.ffmpeg.is_some();
        let changed = {
            let mut v = self.video.lock().unwrap();
            let changed = *v != Some(on);
            *v = Some(on);
            changed
        };
        if changed {
            self.desktop.set_video(on).await;
        }
    }

    pub async fn reset(&self, size: Option<Resolution>, wait: Duration) -> ResetOutcome {
        let _guard = self.restart_lock.lock().await;
        let res = {
            let mut r = self.resolution.lock().unwrap();
            if let Some(s) = size {
                *r = s;
                self.size_changed_count.fetch_add(1, Ordering::SeqCst);
            }
            *r
        };
        info!("restarting desktop at {res}");
        self.desktop.restart(res).await;
        *self.video.lock().unwrap() = None;
        self.health.store(false, Ordering::SeqCst);
        self.notify();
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

    pub fn reset_size_count(&self) {
        self.size_changed_count.store(0, Ordering::SeqCst);
        self.notify();
    }

    pub fn resolution(&self) -> Resolution {
        *self.resolution.lock().unwrap()
    }
}

/// Recompute health once a second for the long-polling clients.
pub fn spawn_health_monitor(state: Arc<AppState>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            tick.tick().await;
            state.refresh_health();
        }
    });
}
