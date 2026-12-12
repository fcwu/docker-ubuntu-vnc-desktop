//! vncd: PID 1, process supervisor and web gateway of the
//! DeskDuet image.

mod agent;
mod auth;
mod browser;
mod clipboard;
mod conf_d;
mod config;
mod gnome;
mod logind;
mod mcp;
mod procs;
mod programs;
mod rfb;
mod rfbclient;
mod setup;
mod state;
mod supervisor;
mod upload;
mod web;
mod webrtc;
mod wlagent;
mod wlclip;
mod wlime;
mod wlkeys;
mod wlrandr;
mod xagent;
mod xclip;
mod xrandr;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use tokio::net::TcpListener;
use tracing::{error, info, warn};

use crate::clipboard::ClipboardHub;
use crate::config::{Config, Desktop, INTERNAL_API_PORT, NOVNC_PORT, SECRET_VARS, VNC_PORT};
use crate::state::{AppState, SupervisedDesktop};
use crate::supervisor::Supervisor;
use crate::web::web_auth;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("healthcheck") => std::process::exit(healthcheck()),
        Some("logind") => {
            init_log();
            let Some(user) = args.get(1) else {
                eprintln!("usage: vncd logind <user>");
                std::process::exit(2);
            };
            if let Err(e) = logind::main(user) {
                error!("logind: {e:#}");
                std::process::exit(1);
            }
            return;
        }
        Some("--version" | "version") => {
            println!("vncd {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        _ => {}
    }
    init_log();
    if let Err(e) = run() {
        error!("{e:#}");
        std::process::exit(1);
    }
}

fn init_log() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("VNCD_LOG")
                .unwrap_or_else(|_| "info".into()),
        )
        .with_target(false)
        .init();
}

/// `HEALTHCHECK` entry: ask the loopback API listener.
fn healthcheck() -> i32 {
    let check = || -> std::io::Result<bool> {
        let addr = SocketAddr::from(([127, 0, 0, 1], INTERNAL_API_PORT));
        let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
        s.set_read_timeout(Some(Duration::from_secs(5)))?;
        s.write_all(b"GET /api/health HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
        let mut buf = String::new();
        s.read_to_string(&mut buf)?;
        Ok(buf.starts_with("HTTP/1.0 200") || buf.starts_with("HTTP/1.1 200"))
    };
    match check() {
        Ok(true) => 0,
        Ok(false) => {
            eprintln!("unhealthy");
            1
        }
        Err(e) => {
            eprintln!("health check failed: {e}");
            1
        }
    }
}

fn run() -> Result<()> {
    let cfg = Config::from_env()?;
    info!(
        "vncd {} starting: desktop={:?} user={} resolution={}",
        env!("CARGO_PKG_VERSION"),
        cfg.desktop,
        cfg.user,
        cfg.initial_resolution()
    );
    if let Some(w) = cfg.removed_https_warning() {
        warn!("{w}");
    }
    if let Some(w) = cfg.ignored_xvnc_args_warning() {
        warn!("{w}");
    }
    if let Some(w) = cfg.removed_x11vnc_warning() {
        warn!("{w}");
    }
    if let Some(w) = cfg.ignored_http_password_warning() {
        warn!("{w}");
    }
    if let Some(w) = cfg.open_web_warning() {
        warn!("{w}");
    }
    let password_file = setup::run(&cfg)?;
    // Still single-threaded here, so editing the environment is sound.
    for k in SECRET_VARS {
        unsafe { std::env::remove_var(k) };
    }
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    rt.block_on(serve(cfg, password_file))
}

/// Bind the WebRTC port and run capture and encoders while peers watch.
/// Without it the desktop still works over VNC.
fn start_webrtc(cfg: &Config, state: &Arc<AppState>, source: webrtc::media::Source) {
    let Some(ffmpeg) = cfg.ffmpeg.clone() else {
        warn!("WebRTC is off: ffmpeg is not installed");
        return;
    };
    match webrtc::WebRtc::bind(cfg.webrtc_port) {
        Ok(w) => {
            info!("WebRTC on UDP port {}", w.port());
            webrtc::media::spawn(
                w.clone(),
                webrtc::media::Settings {
                    ffmpeg,
                    source,
                    runtime_dir: cfg.runtime_dir(),
                    user: cfg.user.clone(),
                },
            );
            state.set_webrtc(w);
        }
        Err(e) => warn!("WebRTC is off, the desktop shows through VNC only: {e:#}"),
    }
}

async fn serve(cfg: Config, password_file: Option<std::path::PathBuf>) -> Result<()> {
    procs::become_subreaper();
    procs::start_reaper()?;

    let mut specs = programs::x_group(&cfg, cfg.initial_resolution(), password_file.as_deref());
    let mut extra = conf_d::load_dir(&cfg.extra_program_dir);
    for p in &mut extra {
        programs::extra_program_env(&cfg, p);
        info!(
            "extra program {} from {}",
            p.name,
            cfg.extra_program_dir.display()
        );
    }
    specs.extend(extra);
    let sup = Supervisor::new(specs);

    let hub = ClipboardHub::new();
    let gnome =
        (cfg.desktop == Desktop::GnomeWayland).then(|| gnome::Gnome::new(&cfg, hub.clone()));
    let desktop = Arc::new(SupervisedDesktop {
        cfg: cfg.clone(),
        sup: sup.clone(),
        password_file,
        gnome: gnome.clone(),
    });
    let ime = Arc::new(wlime::Ime::default());
    let agent: Arc<dyn agent::Agent> = match (&gnome, cfg.desktop) {
        (Some(g), _) => Arc::new(gnome::agent::GnomeAgent::new(g.clone())),
        (None, Desktop::Labwc) => Arc::new(wlagent::WlAgent::new(
            programs::wayland_socket(&cfg),
            Some(ime.clone()),
        )),
        (None, _) => Arc::new(xagent::XAgent::default()),
    };
    let state = AppState::with_parts(cfg.clone(), desktop, agent, hub.clone());
    state::spawn_health_monitor(state.clone());
    if !cfg.desktop.is_wayland() {
        xclip::spawn(state.clipboard.clone());
    }

    start_listeners(&cfg, state.clone()).await?;
    if let Some(g) = &gnome {
        let listener = TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], VNC_PORT)))
            .await
            .with_context(|| format!("cannot listen on port {VNC_PORT}"))?;
        rfb::spawn(
            listener,
            Arc::new(rfb::Server {
                gnome: g.clone(),
                password: cfg.vnc_password.clone(),
                hub: hub.clone(),
            }),
        );
    }
    sup.start_all().await;
    match &gnome {
        Some(g) => {
            g.spawn();
            start_webrtc(
                &cfg,
                &state,
                webrtc::media::Source::Screen(g.screen.clone()),
            );
        }
        None if cfg.desktop.is_wayland() => {
            start_webrtc(
                &cfg,
                &state,
                webrtc::media::Source::Wlr(programs::wayland_socket(&cfg)),
            );
            // The Wayland socket exists once start_all returns.
            wlclip::spawn(state.clipboard.clone(), programs::wayland_socket(&cfg));
            wlime::spawn(ime, programs::wayland_socket(&cfg));
            let res = cfg.initial_resolution();
            if let Err(e) = state.desktop.resize(res).await {
                warn!("cannot set the screen to {res}: {e:#}");
            }
        }
        None => {}
    }
    info!("desktop started");

    wait_for_shutdown().await;
    info!("shutting down");
    if cfg.agent_api && browser::close(browser::CDP_PORT, browser::CLOSE_TIMEOUT).await {
        info!("Chromium closed");
    }
    tokio::time::timeout(Duration::from_secs(20), sup.stop_all())
        .await
        .ok();
    info!("bye");
    Ok(())
}

async fn start_listeners(cfg: &Config, state: Arc<AppState>) -> Result<()> {
    let auth = web_auth(cfg);
    if let Some(a) = auth.clone() {
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(3600));
            loop {
                tick.tick().await;
                a.sweep();
            }
        });
    }
    let public = web::app(state.clone(), auth.clone());

    let bind = |port: u16| async move {
        TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], port)))
            .await
            .with_context(|| format!("cannot listen on port {port}"))
    };

    let http = bind(cfg.http_port).await?;
    info!("listening on http://0.0.0.0:{}", cfg.http_port);
    tokio::spawn(serve_plain(http, public.clone()));

    match bind(NOVNC_PORT).await {
        Ok(l) => {
            tokio::spawn(serve_plain(l, web::app(state.clone(), auth)));
        }
        Err(e) => warn!("{e:#}"),
    }

    let internal = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], INTERNAL_API_PORT)))
        .await
        .with_context(|| format!("cannot listen on 127.0.0.1:{INTERNAL_API_PORT}"))?;
    tokio::spawn(serve_plain(internal, web::app(state.clone(), None)));

    Ok(())
}

async fn serve_plain(
    listener: TcpListener,
    svc: axum::routing::RouterIntoService<axum::body::Body>,
) {
    let make = axum::ServiceExt::<axum::extract::Request>::into_make_service_with_connect_info::<
        SocketAddr,
    >(svc);
    if let Err(e) = axum::serve(listener, make).await {
        error!("http listener failed: {e}");
    }
}

async fn wait_for_shutdown() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).expect("SIGTERM handler");
    let mut int = signal(SignalKind::interrupt()).expect("SIGINT handler");
    let mut quit = signal(SignalKind::quit()).expect("SIGQUIT handler");
    tokio::select! {
        _ = term.recv() => {}
        _ = int.recv() => {}
        _ = quit.recv() => {}
    }
}
