//! vncd: PID 1, process supervisor and web gateway of the
//! docker-ubuntu-vnc-desktop image.

mod clipboard;
mod conf_d;
mod config;
mod procs;
mod programs;
mod setup;
mod state;
mod supervisor;
mod web;
mod xclip;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use tokio::net::TcpListener;
use tracing::{error, info, warn};

use crate::config::{Config, INTERNAL_API_PORT, NOVNC_PORT, SECRET_VARS};
use crate::state::{AppState, SupervisedDesktop};
use crate::supervisor::Supervisor;
use crate::web::BasicAuth;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("healthcheck") => std::process::exit(healthcheck()),
        Some("--version" | "version") => {
            println!("vncd {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        _ => {}
    }
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("VNCD_LOG")
                .unwrap_or_else(|_| "info".into()),
        )
        .with_target(false)
        .init();
    if let Err(e) = run() {
        error!("{e:#}");
        std::process::exit(1);
    }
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

async fn serve(cfg: Config, password_file: Option<std::path::PathBuf>) -> Result<()> {
    procs::become_subreaper();
    procs::start_reaper()?;

    let mut specs = programs::x_group(&cfg, cfg.initial_resolution(), password_file.as_deref());
    let extra = conf_d::load_dir(&cfg.extra_program_dir);
    for p in &extra {
        info!(
            "extra program {} from {}",
            p.name,
            cfg.extra_program_dir.display()
        );
    }
    specs.extend(extra);
    let sup = Supervisor::new(specs);

    let desktop = Arc::new(SupervisedDesktop {
        cfg: cfg.clone(),
        sup: sup.clone(),
        password_file,
    });
    let state = AppState::new(cfg.clone(), desktop);
    state::spawn_health_monitor(state.clone());
    xclip::spawn(state.clipboard.clone());

    start_listeners(&cfg, state.clone()).await?;
    sup.start_all().await;
    info!("desktop started");

    wait_for_shutdown().await;
    info!("shutting down");
    tokio::time::timeout(Duration::from_secs(20), sup.stop_all())
        .await
        .ok();
    info!("bye");
    Ok(())
}

async fn start_listeners(cfg: &Config, state: Arc<AppState>) -> Result<()> {
    let auth = BasicAuth::from_config(cfg);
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

    if let Some(port) = cfg.ssl_port {
        if cfg.ssl_cert.exists() && cfg.ssl_key.exists() {
            #[allow(deprecated)]
            let _ = rustls::crypto::ring::default_provider().install_default();
            let tls =
                axum_server::tls_rustls::RustlsConfig::from_pem_file(&cfg.ssl_cert, &cfg.ssl_key)
                    .await
                    .with_context(|| {
                        format!(
                            "cannot load {} / {}",
                            cfg.ssl_cert.display(),
                            cfg.ssl_key.display()
                        )
                    })?;
            let addr = SocketAddr::from(([0, 0, 0, 0], port));
            info!("listening on https://{addr}");
            let svc = tower::ServiceExt::map_request(
                public,
                |r: axum::http::Request<hyper::body::Incoming>| r.map(axum::body::Body::new),
            );
            tokio::spawn(async move {
                let make = tower::make::Shared::new(svc);
                if let Err(e) = axum_server::bind_rustls(addr, tls).serve(make).await {
                    error!("https listener failed: {e}");
                }
            });
        } else {
            warn!(
                "SSL_PORT is set but {} or {} is missing; serving plain HTTP only",
                cfg.ssl_cert.display(),
                cfg.ssl_key.display()
            );
        }
    }
    Ok(())
}

async fn serve_plain(
    listener: TcpListener,
    svc: axum::routing::RouterIntoService<axum::body::Body>,
) {
    let make = axum::ServiceExt::<axum::extract::Request>::into_make_service(svc);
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
