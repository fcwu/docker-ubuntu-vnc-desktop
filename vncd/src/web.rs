//! HTTP gateway: web client, API, VNC WebSocket bridge and FLV stream.

use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Json, Response};
use axum::routing::{get, post};
use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::json;
use subtle::ConstantTimeEq;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tower::{Layer, ServiceExt as _};
use tower_http::services::ServeDir;
use tower_http::set_header::SetResponseHeaderLayer;
use tracing::{info, warn};

use crate::agent::{self, Bounds, InputRequest};
use crate::clipboard::{self, ClipboardHub, Origin};
use crate::config::{Config, DISPLAY, Resolution, VNC_PORT};
use crate::mcp;
use crate::procs;
use crate::state::{AppState, ResetOutcome};
use crate::upload;

pub const STATE_WAIT: Duration = Duration::from_secs(30);
pub const RESET_WAIT: Duration = Duration::from_secs(40);

#[derive(Clone)]
struct Ctx {
    state: Arc<AppState>,
}

/// Credentials checked on the public listeners.
#[derive(Clone)]
pub struct BasicAuth {
    expected: Vec<u8>,
}

impl BasicAuth {
    pub fn from_config(cfg: &Config) -> Option<Self> {
        cfg.http_password.as_ref().map(|pw| Self {
            expected: format!("{}:{}", cfg.user, pw).into_bytes(),
        })
    }

    fn check(&self, headers: &HeaderMap) -> bool {
        let Some(value) = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
        else {
            return false;
        };
        let Some(encoded) = value
            .strip_prefix("Basic ")
            .or_else(|| value.strip_prefix("basic "))
        else {
            return false;
        };
        let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(encoded.trim()) else {
            return false;
        };
        decoded.len() == self.expected.len() && bool::from(decoded.ct_eq(&self.expected))
    }
}

async fn require_auth(State(auth): State<BasicAuth>, req: Request, next: Next) -> Response {
    if auth.check(req.headers()) {
        return next.run(req).await;
    }
    let mut res = StatusCode::UNAUTHORIZED.into_response();
    res.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        HeaderValue::from_static("Basic realm=\"Private Property\""),
    );
    res
}

/// Map a request path onto the router's paths: strip `RELATIVE_URL_ROOT`
/// and send any `.../websockify` to `/websockify`, the way the nginx
/// configuration of the previous image did.
pub fn rewrite_path(path: &str, root: Option<&str>) -> String {
    let mut p = path.to_string();
    if let Some(root) = root {
        let prefix = format!("/{root}");
        if p == prefix {
            p = "/".into();
        } else if let Some(rest) = p.strip_prefix(&prefix).filter(|r| r.starts_with('/')) {
            p = rest.to_string();
        }
    }
    if p.ends_with("/websockify") {
        return "/websockify".into();
    }
    if let Some(i) = p.find("/api/") {
        return p[i..].to_string();
    }
    p
}

fn rewrite_uri(uri: &Uri, root: Option<&str>) -> Option<Uri> {
    let new_path = rewrite_path(uri.path(), root);
    if new_path == uri.path() {
        return None;
    }
    let pq = match uri.query() {
        Some(q) => format!("{new_path}?{q}"),
        None => new_path,
    };
    pq.parse().ok()
}

/// Build the service for one listener.
pub fn app(
    state: Arc<AppState>,
    auth: Option<BasicAuth>,
) -> axum::routing::RouterIntoService<Body> {
    let ctx = Ctx {
        state: state.clone(),
    };
    // no-cache makes browsers check Last-Modified, so an upgraded image's
    // pages and scripts take effect on the next load.
    let frontend = SetResponseHeaderLayer::overriding(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache"),
    )
    .layer(ServeDir::new(&state.cfg.frontend_dir).append_index_html_on_directories(true));
    let agent_routes = Router::new()
        .route("/api/screenshot", get(api_screenshot))
        .route("/api/input", post(api_input))
        .route("/api/windows", get(api_windows))
        .route("/api/mcp", post(api_mcp).get(mcp_get))
        .route_layer(middleware::from_fn_with_state(ctx.clone(), agent_guard));
    let type_route = Router::new()
        .route("/api/type", post(api_type))
        .route_layer(middleware::from_fn(type_guard));
    let mut router = Router::new()
        .merge(agent_routes)
        .merge(type_route)
        .route("/api/state", get(api_state))
        .route("/api/health", get(api_health))
        .route("/api/reset", get(api_reset))
        .route("/api/live.flv", get(live_flv))
        .route("/resize", get(resize))
        .route("/websockify", get(websockify))
        .route("/api/clipboard", get(clipboard_ws))
        .route("/api/webrtc", get(webrtc_ws))
        .route(
            "/api/upload",
            post(api_upload).layer(DefaultBodyLimit::disable()),
        )
        .fallback_service(frontend)
        .with_state(ctx);
    if let Some(a) = auth {
        router = router.layer(middleware::from_fn_with_state(a, require_auth));
    }
    let root = state.cfg.relative_url_root.clone();
    // Rewriting has to happen before routing, so it wraps the router.
    let rewrite = tower::layer::layer_fn(move |svc: Router| {
        let root = root.clone();
        svc.map_request(move |mut req: Request| {
            if let Some(uri) = rewrite_uri(req.uri(), root.as_deref()) {
                *req.uri_mut() = uri;
            }
            req
        })
    });
    Router::new()
        .fallback_service(rewrite.layer(router))
        .into_service()
}

#[derive(Deserialize)]
struct StateQuery {
    id: Option<i64>,
}

async fn api_state(State(ctx): State<Ctx>, Query(q): Query<StateQuery>) -> Json<serde_json::Value> {
    ctx.state.wait(q.id.unwrap_or(-1), STATE_WAIT).await;
    ctx.state.refresh_health();
    Json(json!({ "code": 200, "data": ctx.state.snapshot() }))
}

async fn api_health(State(ctx): State<Ctx>) -> Response {
    if ctx.state.refresh_health() {
        "success".into_response()
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "unhealthy").into_response()
    }
}

#[derive(Deserialize)]
struct ResetQuery {
    w: Option<String>,
    h: Option<String>,
}

async fn api_reset(State(ctx): State<Ctx>, Query(q): Query<ResetQuery>) -> Json<serde_json::Value> {
    let size = match (q.w, q.h) {
        (Some(w), Some(h)) => {
            let parsed = w
                .parse::<u32>()
                .ok()
                .zip(h.parse::<u32>().ok())
                .map(|(w, h)| Resolution::new(w, h));
            match parsed {
                Some(Ok(r)) => Some(r),
                Some(Err(e)) => return Json(json!({ "code": 400, "errorMessage": e.to_string() })),
                None => {
                    return Json(
                        json!({ "code": 400, "errorMessage": "w and h must be integers" }),
                    );
                }
            }
        }
        _ => None,
    };
    match ctx.state.reset(size, RESET_WAIT).await {
        ResetOutcome::Ready => Json(json!({ "code": 200 })),
        ResetOutcome::NotReady => Json(json!({
            "code": 500,
            "errorMessage": "service is not ready, please restart container",
        })),
    }
}

async fn resize(State(ctx): State<Ctx>) -> Html<&'static str> {
    ctx.state.reset_size_count();
    Html(
        "<html><head><script type=\"text/javascript\">var h=window.location.href;\
         window.location.href=h.substring(0,h.length-6);</script></head></html>",
    )
}

/// WebRTC signaling: each text message from the browser is an SDP offer,
/// answered with an SDP answer. Peers made on this connection go away when
/// it closes.
async fn webrtc_ws(
    State(ctx): State<Ctx>,
    headers: HeaderMap,
    ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    if !ctx.state.cfg.desktop.is_wayland() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(webrtc) = ctx.state.webrtc() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "WebRTC is off: WEBRTC_PORT could not be bound",
        )
            .into_response();
    };
    if headers
        .get("sec-fetch-site")
        .is_some_and(|v| v == "cross-site")
    {
        warn!("webrtc: refusing a cross-site request");
        return (StatusCode::FORBIDDEN, "cross-site request").into_response();
    }
    let ws = match ws {
        Ok(ws) => ws,
        Err(r) => return r.into_response(),
    };
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let fixed = ctx.state.cfg.webrtc_host.clone();
    ws.on_upgrade(move |ws| webrtc_session(ws, webrtc, fixed, host))
}

async fn webrtc_session(
    mut ws: WebSocket,
    webrtc: Arc<crate::webrtc::WebRtc>,
    fixed: Option<String>,
    host: Option<String>,
) {
    let mut peers = Vec::new();
    while let Some(Ok(msg)) = ws.recv().await {
        let text = match msg {
            Message::Text(t) => t,
            Message::Close(_) => break,
            _ => continue,
        };
        let reply = match serde_json::from_str::<str0m::change::SdpOffer>(&text) {
            Err(_) => json!({ "error": "expected an SDP offer" }),
            Ok(offer) => {
                let (fixed, host) = (fixed.clone(), host.clone());
                let ip = tokio::task::spawn_blocking(move || {
                    crate::webrtc::candidate::candidate_ip(
                        fixed.as_deref(),
                        host.as_deref(),
                        |name| {
                            use std::net::ToSocketAddrs;
                            (name, 0)
                                .to_socket_addrs()
                                .map(|a| a.map(|s| s.ip()).collect())
                                .unwrap_or_default()
                        },
                    )
                })
                .await
                .ok()
                .flatten();
                match ip {
                    None => {
                        json!({ "error": "cannot tell the address for the ICE candidate; set WEBRTC_HOST" })
                    }
                    Some(ip) => {
                        match webrtc.add_peer(offer, std::net::SocketAddr::new(ip, webrtc.port())) {
                            Ok((id, answer)) => {
                                peers.push(id);
                                serde_json::to_value(&answer).unwrap_or_default()
                            }
                            Err(e) => json!({ "error": format!("{e:#}") }),
                        }
                    }
                }
            }
        };
        if ws
            .send(Message::Text(reply.to_string().into()))
            .await
            .is_err()
        {
            break;
        }
    }
    for id in peers {
        webrtc.remove_peer(id);
    }
}

async fn clipboard_ws(State(ctx): State<Ctx>, ws: WebSocketUpgrade) -> Response {
    let hub = ctx.state.clipboard.clone();
    // Room for JSON escaping; larger text is rejected after parsing.
    ws.max_message_size(8 * clipboard::MAX_TEXT_BYTES)
        .on_upgrade(move |ws| clipboard_session(ws, hub))
}

/// One browser connection to the clipboard: send the current text, then
/// relay changes both ways until either side closes.
async fn clipboard_session(ws: WebSocket, hub: Arc<ClipboardHub>) {
    let id = hub.new_client();
    // Subscribe before reading the current text so no change is missed.
    let mut changes = hub.subscribe();
    let (mut tx, mut rx) = ws.split();
    let initial = clipboard::server_message(&hub.current(), true);
    if tx.send(Message::Text(initial.into())).await.is_err() {
        return;
    }
    let up = async {
        while let Some(Ok(msg)) = rx.next().await {
            match msg {
                Message::Text(t) => match clipboard::parse_client_message(&t) {
                    Some(text) => {
                        hub.set(&text, Origin::Browser(id));
                    }
                    None => warn!("clipboard: ignoring an invalid or oversized message"),
                },
                Message::Close(_) => break,
                _ => {}
            }
        }
    };
    let down = async {
        loop {
            let text = match changes.recv().await {
                Ok(c) if c.origin == Origin::Browser(id) => continue,
                Ok(c) => c.text,
                // Missed some changes: the latest text is what matters.
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => hub.current(),
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            };
            let msg = clipboard::server_message(&text, false);
            if tx.send(Message::Text(msg.into())).await.is_err() {
                break;
            }
        }
    };
    tokio::select! {
        _ = up => {}
        _ = down => {}
    }
}

/// Host and port of an `Origin` value such as `https://example.com:8443`.
fn origin_host(origin: &str) -> Option<&str> {
    let rest = origin.split_once("://")?.1;
    Some(rest.split('/').next().unwrap_or(rest))
}

/// Gate for the agent endpoints: off unless `AGENT_API`, and closed to
/// requests from other sites.
async fn agent_guard(State(ctx): State<Ctx>, req: Request, next: Next) -> Response {
    if !ctx.state.cfg.agent_api {
        return StatusCode::NOT_FOUND.into_response();
    }
    let h = req.headers();
    if let Some(origin) = h.get(header::ORIGIN) {
        let host = h.get(header::HOST).and_then(|v| v.to_str().ok());
        let same = origin
            .to_str()
            .ok()
            .and_then(origin_host)
            .zip(host)
            .is_some_and(|(o, h)| o.eq_ignore_ascii_case(h));
        if !same {
            warn!("agent api: refusing a request from origin {origin:?}");
            return (StatusCode::FORBIDDEN, "cross-site request").into_response();
        }
    }
    if req.method() == axum::http::Method::POST {
        let json = h
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"));
        if !json {
            return (
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "Content-Type must be application/json",
            )
                .into_response();
        }
    }
    next.run(req).await
}

fn api_error(status: StatusCode, e: &anyhow::Error) -> Response {
    (
        status,
        Json(json!({ "code": status.as_u16(), "errorMessage": format!("{e:#}") })),
    )
        .into_response()
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> anyhow::Result<T> {
    tokio::task::spawn_blocking(f).await?
}

async fn api_screenshot(State(ctx): State<Ctx>, Query(bounds): Query<Bounds>) -> Response {
    let agent = ctx.state.agent.clone();
    match blocking(move || agent.screenshot(bounds)).await {
        Ok(s) => (
            [
                (header::CONTENT_TYPE, "image/png".to_string()),
                (header::CACHE_CONTROL, "no-store".to_string()),
                (
                    header::HeaderName::from_static("x-screen-width"),
                    s.screen_width.to_string(),
                ),
                (
                    header::HeaderName::from_static("x-screen-height"),
                    s.screen_height.to_string(),
                ),
            ],
            s.png,
        )
            .into_response(),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

async fn api_input(State(ctx): State<Ctx>, body: axum::body::Bytes) -> Response {
    let req: InputRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => return api_error(StatusCode::BAD_REQUEST, &e.into()),
    };
    let agent = ctx.state.agent.clone();
    let size = match blocking({
        let agent = agent.clone();
        move || agent.screen_size()
    })
    .await
    {
        Ok(s) => s,
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &e),
    };
    let steps = match agent::plan(&req.actions, size) {
        Ok(s) => s,
        Err(e) => return api_error(StatusCode::BAD_REQUEST, &e),
    };
    match blocking(move || agent.run(&steps)).await {
        Ok(()) => Json(json!({ "code": 200 })).into_response(),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

/// Refuse requests the browser marks as coming from another site and bodies
/// that are not JSON. `Origin` is not compared with `Host`, which reverse
/// proxies often rewrite.
async fn type_guard(req: Request, next: Next) -> Response {
    let h = req.headers();
    let fetch_site = h.get("sec-fetch-site").and_then(|v| v.to_str().ok());
    if fetch_site.is_some_and(|s| s != "same-origin" && s != "none") {
        warn!("type api: refusing a {fetch_site:?} request");
        return (StatusCode::FORBIDDEN, "cross-site request").into_response();
    }
    let json = h
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"));
    if !json {
        return (
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Content-Type must be application/json",
        )
            .into_response();
    }
    next.run(req).await
}

/// Most characters one `/api/type` request may hold.
const MAX_TYPE_CHARS: usize = 4096;
/// Quiet time on VNC connections before `/api/type` types in labwc.
const VNC_QUIET: Duration = Duration::from_millis(50);

#[derive(Deserialize)]
struct TypeRequest {
    text: String,
}

/// Type text from the web client's input method bridge. Served without
/// `AGENT_API`: it can do no more than the VNC connection behind the same
/// password.
async fn api_type(State(ctx): State<Ctx>, body: axum::body::Bytes) -> Response {
    let req: TypeRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => return api_error(StatusCode::BAD_REQUEST, &e.into()),
    };
    if req.text.chars().count() > MAX_TYPE_CHARS {
        let e = anyhow::anyhow!("text holds more than {MAX_TYPE_CHARS} characters");
        return api_error(StatusCode::BAD_REQUEST, &e);
    }
    let syms = match req
        .text
        .chars()
        .map(agent::char_keysym)
        .collect::<anyhow::Result<Vec<_>>>()
    {
        Ok(s) => s,
        Err(e) => return api_error(StatusCode::BAD_REQUEST, &e),
    };
    if !syms.is_empty() {
        if ctx.state.cfg.desktop.is_wayland() {
            // VNC keys reach labwc through wayvnc, this text through vncd,
            // with no order between them.
            ctx.state.vnc_quiet(VNC_QUIET).await;
        }
        let agent = ctx.state.agent.clone();
        if let Err(e) = blocking(move || agent.type_text(syms, &req.text)).await {
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, &e);
        }
    }
    Json(json!({ "code": 200 })).into_response()
}

async fn api_windows(State(ctx): State<Ctx>) -> Response {
    let agent = ctx.state.agent.clone();
    match blocking(move || agent.windows()).await {
        Ok(w) => Json(json!({ "code": 200, "data": w })).into_response(),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

async fn api_mcp(State(ctx): State<Ctx>, body: axum::body::Bytes) -> Response {
    match mcp::handle(ctx.state.agent.clone(), &body).await {
        Some(reply) => Json(reply).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

/// This server does not stream to clients, so the GET stream is not
/// offered.
async fn mcp_get() -> Response {
    (StatusCode::METHOD_NOT_ALLOWED, [(header::ALLOW, "POST")]).into_response()
}

#[derive(Deserialize)]
struct UploadQuery {
    name: Option<String>,
}

fn upload_error(status: StatusCode, message: &str) -> Response {
    (
        status,
        Json(json!({"code": status.as_u16(), "errorMessage": message})),
    )
        .into_response()
}

/// Refuse what a page on another site can send without a CORS preflight:
/// a safelisted content type, or a request the browser marks cross-site.
fn upload_request_error(headers: &HeaderMap) -> Option<Response> {
    let fetch_site = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok());
    if fetch_site.is_some_and(|s| s != "same-origin" && s != "none") {
        return Some(upload_error(
            StatusCode::FORBIDDEN,
            "uploads from other sites are refused",
        ));
    }
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .map(|v| v.trim().to_ascii_lowercase());
    if content_type.as_deref() != Some("application/octet-stream") {
        return Some(upload_error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Content-Type must be application/octet-stream",
        ));
    }
    None
}

/// The uid and gid of the desktop user, when vncd can give files away.
fn upload_owner(user: &str) -> Option<(u32, u32)> {
    if !nix::unistd::Uid::effective().is_root() {
        return None;
    }
    let u = nix::unistd::User::from_name(user).ok().flatten()?;
    Some((u.uid.as_raw(), u.gid.as_raw()))
}

async fn api_upload(
    State(ctx): State<Ctx>,
    Query(q): Query<UploadQuery>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if let Some(res) = upload_request_error(&headers) {
        return res;
    }
    let name = q.name.unwrap_or_default();
    if let Err(e) = upload::check_name(&name) {
        return upload_error(StatusCode::BAD_REQUEST, e);
    }
    let cfg = &ctx.state.cfg;
    let owner = upload_owner(&cfg.user);
    match upload::save(&cfg.upload_dir, &name, body.into_data_stream(), owner).await {
        Ok(stored) => {
            info!("upload: stored {}", cfg.upload_dir.join(&stored).display());
            Json(json!({"code": 200, "data": {"name": stored}})).into_response()
        }
        Err(e) => {
            warn!("upload of {name:?} failed: {e}");
            upload_error(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string())
        }
    }
}

async fn websockify(State(ctx): State<Ctx>, ws: WebSocketUpgrade) -> Response {
    ws.protocols(["binary"])
        .on_upgrade(move |ws| bridge(ws, ctx.state))
}

async fn bridge(ws: WebSocket, state: Arc<AppState>) {
    let tcp = match TcpStream::connect(("127.0.0.1", VNC_PORT)).await {
        Ok(t) => t,
        Err(e) => {
            warn!("websockify: cannot connect to VNC server: {e}");
            return;
        }
    };
    let _ = tcp.set_nodelay(true);
    let (mut tcp_rd, mut tcp_wr) = tcp.into_split();
    let (mut ws_tx, mut ws_rx) = ws.split();
    let up = async {
        while let Some(Ok(msg)) = ws_rx.next().await {
            match msg {
                Message::Binary(b) => {
                    state.note_vnc_input();
                    if tcp_wr.write_all(&b).await.is_err() {
                        break;
                    }
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
        let _ = tcp_wr.shutdown().await;
    };
    let down = async {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match tcp_rd.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if ws_tx
                        .send(Message::Binary(buf[..n].to_vec().into()))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
        let _ = ws_tx.send(Message::Close(None)).await;
    };
    // Whichever side closes first ends the bridge.
    tokio::select! {
        _ = up => {}
        _ = down => {}
    }
}

/// ffmpeg arguments for the FLV stream. `audio` is the ALSA capture device.
pub fn ffmpeg_args(res: Resolution, audio: Option<&str>) -> Vec<String> {
    const FPS: &str = "20";
    let w = res.width - res.width % 2;
    let h = res.height - res.height % 2;
    let pixels = u64::from(w) * u64::from(h);
    // Bitrate factor from the original implementation (720p ≈ 3.5 Mbit/s).
    let maxrate = pixels / 265;
    let mut a: Vec<String> = Vec::new();
    let mut push = |v: &[&str]| a.extend(v.iter().map(|s| s.to_string()));
    push(&["-hide_banner", "-loglevel", "error"]);
    if let Some(dev) = audio {
        push(&["-f", "alsa", "-i", dev]);
    }
    push(&[
        "-video_size",
        &format!("{w}x{h}"),
        "-framerate",
        FPS,
        "-f",
        "x11grab",
        "-draw_mouse",
        "1",
        "-i",
        DISPLAY,
    ]);
    push(&[
        "-r",
        FPS,
        "-g",
        FPS,
        "-flags:v",
        "+global_header",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
    ]);
    push(&["-pix_fmt", "yuv420p", "-bsf:v", "dump_extra=freq=keyframe"]);
    push(&[
        "-maxrate",
        &format!("{maxrate}k"),
        "-bufsize",
        &format!("{}k", maxrate / 3),
    ]);
    if audio.is_some() {
        push(&["-ar", "44100", "-c:a", "libmp3lame"]);
    }
    push(&["-tune", "zerolatency", "-f", "flv", "pipe:1"]);
    a
}

const FLV_STALL_SECS: u64 = 10;

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

struct KillOnDrop(nix::unistd::Pid);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        info!("live.flv: stopping ffmpeg pid {}", self.0);
        procs::signal_group(self.0, nix::sys::signal::Signal::SIGKILL);
    }
}

async fn live_flv(State(ctx): State<Ctx>) -> Response {
    if ctx.state.cfg.desktop.is_wayland() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "code": 503,
                "errorMessage": "the labwc desktop streams over WebRTC, not /api/live.flv"
            })),
        )
            .into_response();
    }
    let Some(ffmpeg) = ctx.state.cfg.ffmpeg.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "code": 503,
                "errorMessage": "video mode needs ffmpeg; build the image with --build-arg VIDEO=true"
            })),
        )
            .into_response();
    };
    let audio = std::path::Path::new("/dev/snd")
        .exists()
        .then(|| ctx.state.cfg.alsa_capture_device());
    let args = ffmpeg_args(ctx.state.resolution(), audio.as_deref());
    info!("live.flv: ffmpeg {}", args.join(" "));
    let mut cmd = Command::new(ffmpeg);
    cmd.args(&args)
        .env("DISPLAY", DISPLAY)
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    let mut sp = match procs::spawn(&mut cmd, None) {
        Ok(sp) => sp,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "code": 500, "errorMessage": e.to_string() })),
            )
                .into_response();
        }
    };
    let guard = KillOnDrop(sp.pid);
    // A client that stops reading without closing the socket (seen with
    // Chrome after leaving the page) only stalls the stream, so the drop
    // guard never runs. Stop ffmpeg when nobody pulled data for a while.
    let last_read = Arc::new(AtomicU64::new(now_secs()));
    tokio::spawn({
        let last_read = last_read.clone();
        let pid = sp.pid;
        let mut exit = sp.exit;
        async move {
            loop {
                tokio::select! {
                    _ = &mut exit => return,
                    _ = tokio::time::sleep(Duration::from_secs(2)) => {
                        if now_secs().saturating_sub(last_read.load(Ordering::Relaxed)) > FLV_STALL_SECS {
                            warn!("live.flv: client stopped reading, stopping ffmpeg pid {pid}");
                            procs::signal_group(pid, nix::sys::signal::Signal::SIGKILL);
                        }
                    }
                }
            }
        }
    });
    let stdout = sp.child.stdout.take().expect("stdout is piped");
    let pipe = match tokio::net::unix::pipe::Receiver::from_owned_fd(stdout.into()) {
        Ok(p) => p,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    };
    let stream = tokio_util::io::ReaderStream::new(pipe).map(move |chunk| {
        let _keep = &guard;
        last_read.store(now_secs(), Ordering::Relaxed);
        chunk
    });
    (
        [
            (header::CONTENT_TYPE, "video/x-flv"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        Body::from_stream(stream),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Desktop;
    use futures_util::future::BoxFuture;
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn path_rewriting() {
        assert_eq!(rewrite_path("/", None), "/");
        assert_eq!(rewrite_path("/websockify", None), "/websockify");
        assert_eq!(rewrite_path("/any/thing/websockify", None), "/websockify");
        assert_eq!(rewrite_path("/approot/", Some("approot")), "/");
        assert_eq!(rewrite_path("/approot", Some("approot")), "/");
        assert_eq!(
            rewrite_path("/approot/api/state", Some("approot")),
            "/api/state"
        );
        assert_eq!(
            rewrite_path("/approot/static/app.js", Some("approot")),
            "/static/app.js"
        );
        assert_eq!(rewrite_path("/approotx/a", Some("approot")), "/approotx/a");
        assert_eq!(rewrite_path("/x/api/health", None), "/api/health");
        assert_eq!(rewrite_path("/approot/resize", Some("approot")), "/resize");
    }

    #[test]
    fn ffmpeg_arguments() {
        let a = ffmpeg_args(
            Resolution {
                width: 1281,
                height: 721,
            },
            None,
        );
        let s = a.join(" ");
        assert!(s.contains("-video_size 1280x720"));
        assert!(!s.contains("alsa"));
        assert!(s.ends_with("-f flv pipe:1"));
        let s = ffmpeg_args(
            Resolution {
                width: 1280,
                height: 720,
            },
            Some("hw:2,1"),
        )
        .join(" ");
        assert!(s.contains("-f alsa -i hw:2,1"));
        assert!(s.contains("-c:a libmp3lame"));
        assert!(
            s.find("alsa").unwrap() < s.find("x11grab").unwrap(),
            "audio input comes first"
        );
    }

    #[derive(Default)]
    struct Fake {
        healthy: AtomicBool,
        restarts: Mutex<Vec<Resolution>>,
        resizes: Mutex<Vec<Resolution>>,
        resize_fails: AtomicBool,
    }

    impl Desktop for Fake {
        fn healthy(&self) -> bool {
            self.healthy.load(Ordering::SeqCst)
        }
        fn restart(&self, res: Resolution) -> BoxFuture<'_, ()> {
            self.restarts.lock().unwrap().push(res);
            Box::pin(async {})
        }
        fn resize(&self, res: Resolution) -> BoxFuture<'_, anyhow::Result<()>> {
            self.resizes.lock().unwrap().push(res);
            let fail = self.resize_fails.load(Ordering::SeqCst);
            Box::pin(async move {
                if fail {
                    anyhow::bail!("xrandr failed");
                }
                Ok(())
            })
        }
    }

    fn setup(vars: &[(&str, &str)]) -> (Arc<AppState>, Arc<Fake>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<html>client</html>").unwrap();
        let mut m: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        m.insert("VNCD_FRONTEND_DIR".into(), dir.path().display().to_string());
        let cfg = Config::from_lookup(|k| m.get(k).cloned()).unwrap();
        let fake = Arc::new(Fake::default());
        fake.healthy.store(true, Ordering::SeqCst);
        (AppState::new(cfg, fake.clone()), fake, dir)
    }

    /// A directory holding an executable `ffmpeg`, for use as `PATH`.
    fn fake_ffmpeg_dir() -> tempfile::TempDir {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let ff = dir.path().join("ffmpeg");
        std::fs::write(&ff, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(&ff, std::fs::Permissions::from_mode(0o755)).unwrap();
        dir
    }

    async fn get(
        svc: &axum::routing::RouterIntoService<Body>,
        uri: &str,
        auth: Option<&str>,
    ) -> (StatusCode, String) {
        let mut req = Request::builder().uri(uri);
        if let Some(a) = auth {
            let enc = base64::engine::general_purpose::STANDARD.encode(a);
            req = req.header(header::AUTHORIZATION, format!("Basic {enc}"));
        }
        let res = svc
            .clone()
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let body = axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    #[tokio::test]
    async fn static_and_prefix() {
        let (state, _, _d) = setup(&[("RELATIVE_URL_ROOT", "approot")]);
        let svc = app(state, None);
        assert_eq!(
            get(&svc, "/", None).await,
            (StatusCode::OK, "<html>client</html>".into())
        );
        assert_eq!(get(&svc, "/approot/", None).await.1, "<html>client</html>");
        assert_eq!(
            get(&svc, "/approot/api/health", None).await,
            (StatusCode::OK, "success".into())
        );
    }

    #[tokio::test]
    async fn static_files_are_revalidated() {
        // Without Cache-Control a browser keeps the noVNC hook of an older
        // image after an upgrade.
        let (state, _, _d) = setup(&[]);
        let res = app(state, None)
            .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.headers()[header::CACHE_CONTROL], "no-cache");
    }

    #[tokio::test]
    async fn basic_auth() {
        let (state, _, _d) = setup(&[("HTTP_PASSWORD", "pw")]);
        let public = app(state.clone(), BasicAuth::from_config(&state.cfg));
        let (status, _) = get(&public, "/", None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(
            get(&public, "/", Some("root:wrong")).await.0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(get(&public, "/", Some("root:pw")).await.0, StatusCode::OK);
        assert_eq!(
            get(&public, "/websockify", None).await.0,
            StatusCode::UNAUTHORIZED
        );
        let internal = app(state, None);
        assert_eq!(
            get(&internal, "/api/health", None).await,
            (StatusCode::OK, "success".into())
        );
    }

    #[tokio::test]
    async fn health_unavailable() {
        let (state, fake, _d) = setup(&[]);
        fake.healthy.store(false, Ordering::SeqCst);
        let svc = app(state, None);
        assert_eq!(
            get(&svc, "/api/health", None).await,
            (StatusCode::SERVICE_UNAVAILABLE, "unhealthy".into())
        );
    }

    #[tokio::test(start_paused = true)]
    async fn state_long_polling() {
        let ff = fake_ffmpeg_dir();
        let path = ff.path().display().to_string();
        let (state, _fake, _d) = setup(&[("RESOLUTION", "800x600"), ("PATH", &path)]);
        let svc = app(state.clone(), None);
        let (_, body) = get(&svc, "/api/state?id=-1", None).await;
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["code"], 200);
        assert_eq!(v["data"]["width"], 800);
        assert_eq!(v["data"]["config"]["fixedResolution"], true);
        assert_eq!(v["data"]["config"]["sizeChangedCount"], 0);
        assert_eq!(v["data"]["config"]["videoAvailable"], true);
        let id = v["data"]["id"].as_i64().unwrap();

        let before = tokio::time::Instant::now();
        let (_, body) = get(&svc, &format!("/api/state?id={id}"), None).await;
        assert!(
            before.elapsed() >= STATE_WAIT,
            "request with current id must wait"
        );
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["data"]["id"].as_i64().unwrap(), id);

        let waiting = tokio::spawn({
            let svc = svc.clone();
            async move { get(&svc, &format!("/api/state?id={id}&video=true"), None).await }
        });
        tokio::time::sleep(Duration::from_secs(1)).await;
        state.notify();
        let (_, body) = waiting.await.unwrap();
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert!(v["data"]["id"].as_i64().unwrap() > id);
    }

    #[tokio::test]
    async fn wayland_size_comes_back_after_a_crash() {
        let res = Resolution {
            width: 900,
            height: 600,
        };
        for (desktop, restored) in [("labwc", true), ("xfce4", false)] {
            let (state, fake, _d) = setup(&[("VNCD_DESKTOP", desktop)]);
            state.health_tick().await;
            state.reset(Some(res), Duration::ZERO).await;
            fake.resizes.lock().unwrap().clear();
            // labwc crashed and the supervisor started it again at 1280x720.
            fake.healthy.store(false, Ordering::SeqCst);
            state.health_tick().await;
            fake.healthy.store(true, Ordering::SeqCst);
            // A browser polling /api/state sees the change first.
            state.refresh_health();
            state.health_tick().await;
            state.health_tick().await;
            let want: &[Resolution] = if restored { &[res] } else { &[] };
            assert_eq!(*fake.resizes.lock().unwrap(), want, "{desktop}");
        }
    }

    async fn status_with(
        svc: &axum::routing::RouterIntoService<Body>,
        uri: &str,
        headers: &[(&str, &str)],
    ) -> StatusCode {
        let mut req = Request::builder().uri(uri);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        svc.clone()
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap()
            .status()
    }

    const UPGRADE: [(&str, &str); 4] = [
        ("connection", "upgrade"),
        ("upgrade", "websocket"),
        ("sec-websocket-version", "13"),
        ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ=="),
    ];

    fn labwc_with_webrtc(extra: &[(&str, &str)]) -> (Arc<AppState>, tempfile::TempDir) {
        let mut vars = vec![("VNCD_DESKTOP", "labwc")];
        vars.extend_from_slice(extra);
        let (state, _fake, d) = setup(&vars);
        state.set_webrtc(crate::webrtc::WebRtc::bind(0).unwrap());
        (state, d)
    }

    #[tokio::test]
    async fn webrtc_endpoint_guards() {
        let (x11, _f, _d) = setup(&[]);
        assert_eq!(
            status_with(&app(x11, None), "/api/webrtc", &UPGRADE).await,
            StatusCode::NOT_FOUND
        );

        let (unbound, _f2, _d2) = setup(&[("VNCD_DESKTOP", "labwc")]);
        assert_eq!(
            status_with(&app(unbound, None), "/api/webrtc", &UPGRADE).await,
            StatusCode::SERVICE_UNAVAILABLE
        );

        let (state, _d3) = labwc_with_webrtc(&[]);
        let svc = app(state, None);
        let mut cross = UPGRADE.to_vec();
        cross.push(("sec-fetch-site", "cross-site"));
        assert_eq!(
            status_with(&svc, "/api/webrtc", &cross).await,
            StatusCode::FORBIDDEN
        );
        // Past the guards; a oneshot request cannot finish the upgrade
        // (webrtc_signaling does).
        assert_eq!(
            status_with(&svc, "/api/webrtc", &UPGRADE).await,
            StatusCode::UPGRADE_REQUIRED
        );

        let (state, _d4) = labwc_with_webrtc(&[("HTTP_PASSWORD", "pw")]);
        let public = app(state.clone(), BasicAuth::from_config(&state.cfg));
        assert_eq!(
            status_with(&public, "/api/webrtc", &UPGRADE).await,
            StatusCode::UNAUTHORIZED
        );
    }

    #[tokio::test]
    async fn webrtc_state_flags() {
        let ff = fake_ffmpeg_dir();
        let path = ff.path().display().to_string();
        let (state, _d) = labwc_with_webrtc(&[("PATH", &path)]);
        let c = state.snapshot().config;
        assert!(c.webrtc_available);
        assert!(!c.video_available, "?video is for the X11 flavors");
        let (x11, _f, _d2) = setup(&[("PATH", &path)]);
        let c = x11.snapshot().config;
        assert!(!c.webrtc_available);
        assert!(c.video_available);
    }

    #[tokio::test]
    async fn webrtc_signaling() {
        use str0m::media::{Direction, MediaKind};
        let (state, _d) = labwc_with_webrtc(&[("RELATIVE_URL_ROOT", "approot")]);
        let port = state.webrtc().unwrap().port();
        let addr = serve(app(state.clone(), None)).await;

        let mut client = str0m::Rtc::new(std::time::Instant::now());
        let mut change = client.sdp_api();
        change.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
        change.add_media(MediaKind::Audio, Direction::RecvOnly, None, None, None);
        let (offer, pending) = change.apply().unwrap();

        let mut ws = ws_connect(addr, "/approot/api/webrtc").await;
        ws_send(&mut ws, &serde_json::to_string(&offer).unwrap()).await;
        let answer = ws_next(&mut ws).await;
        assert_eq!(answer["type"], "answer");
        let sdp = answer["sdp"].as_str().unwrap();
        // The test connects to 127.0.0.1, so that is the Host header.
        assert!(sdp.contains(&format!("127.0.0.1 {port} typ host")), "{sdp}");
        assert!(sdp.contains("a=ice-lite"), "{sdp}");
        let answer: str0m::change::SdpAnswer = serde_json::from_value(answer).unwrap();
        client.sdp_api().accept_answer(pending, answer).unwrap();

        ws_send(&mut ws, "not an offer").await;
        assert!(ws_next(&mut ws).await["error"].is_string());
    }

    #[tokio::test]
    async fn vnc_username_for_wayvnc() {
        async fn config(vars: &[(&str, &str)]) -> serde_json::Value {
            let (state, _fake, _d) = setup(vars);
            let (_, body) = get(&app(state, None), "/api/state?id=-1", None).await;
            serde_json::from_str::<serde_json::Value>(&body).unwrap()["data"]["config"].clone()
        }
        let labwc = [("VNCD_DESKTOP", "labwc"), ("USER", "doro")];
        let with_pw = [labwc[0], labwc[1], ("VNC_PASSWORD", "pw")];
        // wayvnc's Apple Remote Desktop security asks for a user name.
        assert_eq!(config(&with_pw).await["vncUsername"], "doro");
        assert!(config(&labwc).await.get("vncUsername").is_none());
        assert!(
            config(&[("USER", "doro"), ("VNC_PASSWORD", "pw")])
                .await
                .get("vncUsername")
                .is_none()
        );
    }

    #[tokio::test]
    async fn video_without_ffmpeg() {
        let (state, _fake, _d) = setup(&[("PATH", "/nonexistent")]);
        let svc = app(state, None);
        let (_, body) = get(&svc, "/api/state?id=-1&video=true", None).await;
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["data"]["config"]["videoAvailable"], false);
        let (status, body) = get(&svc, "/api/live.flv", None).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body.contains("VIDEO=true"));
    }

    #[tokio::test]
    async fn no_flv_video_on_labwc() {
        let dir = tempfile::tempdir().unwrap();
        let ffmpeg = dir.path().join("ffmpeg");
        std::fs::write(&ffmpeg, "").unwrap();
        std::fs::set_permissions(&ffmpeg, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
        let path = dir.path().to_str().unwrap();
        let (state, _fake, _d) = setup(&[("VNCD_DESKTOP", "labwc"), ("PATH", path)]);
        assert!(state.cfg.ffmpeg.is_some());
        let (status, body) = get(&app(state, None), "/api/live.flv", None).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body.contains("WebRTC"));
    }

    #[tokio::test]
    async fn reset_resizes_live() {
        let (state, fake, _d) = setup(&[]);
        let svc = app(state.clone(), None);
        let id = state.event_id();
        let (_, body) = get(&svc, "/api/reset?w=1400&h=900", None).await;
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).unwrap()["code"],
            200
        );
        assert_eq!(*fake.resizes.lock().unwrap(), vec![r(1400, 900)]);
        assert!(
            fake.restarts.lock().unwrap().is_empty(),
            "a live resize keeps the desktop"
        );
        assert_eq!(state.snapshot().config.size_changed_count, 1);
        assert_eq!(state.snapshot().width, 1400);
        assert!(state.event_id() > id, "long pollers see the new size");

        let (_, body) = get(&svc, "/api/reset?w=0&h=900", None).await;
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).unwrap()["code"],
            400
        );
        let (_, body) = get(&svc, "/api/reset?w=abc&h=900", None).await;
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).unwrap()["code"],
            400
        );

        let (status, body) = get(&svc, "/resize", None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("h.length-6"));
        assert_eq!(state.snapshot().config.size_changed_count, 0);
    }

    #[tokio::test]
    async fn reset_falls_back_to_restart() {
        let (state, fake, _d) = setup(&[]);
        fake.resize_fails.store(true, Ordering::SeqCst);
        let svc = app(state.clone(), None);
        let (_, body) = get(&svc, "/api/reset?w=1280&h=720", None).await;
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).unwrap()["code"],
            200
        );
        assert_eq!(*fake.resizes.lock().unwrap(), vec![r(1280, 720)]);
        assert_eq!(*fake.restarts.lock().unwrap(), vec![r(1280, 720)]);
        assert_eq!(state.snapshot().width, 1280);
        assert_eq!(state.snapshot().config.size_changed_count, 1);
    }

    #[tokio::test]
    async fn reset_without_size_restarts() {
        let (state, fake, _d) = setup(&[]);
        let svc = app(state.clone(), None);
        let (_, body) = get(&svc, "/api/reset", None).await;
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).unwrap()["code"],
            200
        );
        assert!(fake.resizes.lock().unwrap().is_empty());
        assert_eq!(*fake.restarts.lock().unwrap(), vec![r(1024, 768)]);
        assert_eq!(state.snapshot().config.size_changed_count, 0);
    }

    fn r(width: u32, height: u32) -> Resolution {
        Resolution { width, height }
    }

    async fn serve(svc: axum::routing::RouterIntoService<Body>) -> std::net::SocketAddr {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(l, tower::make::Shared::new(svc)).await.unwrap();
        });
        addr
    }

    type Ws = tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>;

    async fn ws_connect(addr: std::net::SocketAddr, path: &str) -> Ws {
        let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
        tokio_tungstenite::client_async(format!("ws://{addr}{path}"), tcp)
            .await
            .unwrap()
            .0
    }

    async fn ws_next(ws: &mut Ws) -> serde_json::Value {
        use tokio_tungstenite::tungstenite::Message as M;
        loop {
            let m = tokio::time::timeout(Duration::from_secs(5), ws.next())
                .await
                .expect("message in time")
                .unwrap()
                .unwrap();
            if let M::Text(t) = m {
                return serde_json::from_str(&t).unwrap();
            }
        }
    }

    async fn ws_send(ws: &mut Ws, text: &str) {
        ws.send(tokio_tungstenite::tungstenite::Message::Text(text.into()))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn clipboard_channel() {
        use crate::clipboard::Origin;
        let (state, _, _d) = setup(&[("RELATIVE_URL_ROOT", "approot")]);
        state.clipboard.set("你好", Origin::Desktop);
        let addr = serve(app(state.clone(), None)).await;

        let mut a = ws_connect(addr, "/api/clipboard").await;
        assert_eq!(
            ws_next(&mut a).await,
            json!({"text": "你好", "initial": true})
        );
        let mut b = ws_connect(addr, "/approot/api/clipboard").await;
        assert_eq!(ws_next(&mut b).await["initial"], true);

        // Browser to desktop: the hub sees it, the other client gets it,
        // the sender does not get an echo.
        let mut x = state.clipboard.subscribe();
        ws_send(&mut a, r#"{"text":"中文 hello"}"#).await;
        let c = tokio::time::timeout(Duration::from_secs(5), x.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&*c.text, "中文 hello");
        assert!(matches!(c.origin, Origin::Browser(_)));
        assert_eq!(
            ws_next(&mut b).await,
            json!({"text": "中文 hello", "initial": false})
        );

        // Malformed and oversized messages leave the connection open.
        ws_send(&mut a, "garbage").await;
        let big = crate::clipboard::server_message(
            &"a".repeat(crate::clipboard::MAX_TEXT_BYTES + 1),
            false,
        );
        ws_send(&mut a, &big).await;
        assert_eq!(&*state.clipboard.current(), "中文 hello");

        // Desktop to browser reaches both clients, including the earlier sender.
        state.clipboard.set("桌面 desktop", Origin::Desktop);
        assert_eq!(
            ws_next(&mut a).await,
            json!({"text": "桌面 desktop", "initial": false})
        );
        assert_eq!(ws_next(&mut b).await["text"], "桌面 desktop");
    }

    #[tokio::test]
    async fn clipboard_requires_auth() {
        let (state, _, _d) = setup(&[("HTTP_PASSWORD", "pw")]);
        let public = app(state.clone(), BasicAuth::from_config(&state.cfg));
        assert_eq!(
            get(&public, "/api/clipboard", None).await.0,
            StatusCode::UNAUTHORIZED
        );
    }

    /// Agent that records steps and serves a fixed 1920x1080 screen.
    #[derive(Default)]
    struct FakeAgent {
        steps: Mutex<Vec<agent::Step>>,
    }

    impl agent::Agent for FakeAgent {
        fn screen_size(&self) -> anyhow::Result<(u32, u32)> {
            Ok((1920, 1080))
        }
        fn screenshot(&self, max: Bounds) -> anyhow::Result<agent::Screenshot> {
            let (w, h) = agent::fit(1920, 1080, max);
            let rgb = vec![200; (w * h * 3) as usize];
            Ok(agent::Screenshot {
                screen_width: 1920,
                screen_height: 1080,
                width: w,
                height: h,
                png: agent::encode_png(&rgb, w, h)?,
            })
        }
        fn run(&self, steps: &[agent::Step]) -> anyhow::Result<()> {
            self.steps.lock().unwrap().extend_from_slice(steps);
            Ok(())
        }
        fn windows(&self) -> anyhow::Result<agent::WindowList> {
            Ok(agent::WindowList {
                active: Some(7),
                windows: vec![agent::Window {
                    id: 7,
                    title: "終端機".into(),
                    class: "Term".into(),
                    x: Some(0),
                    y: Some(0),
                    width: Some(640),
                    height: Some(480),
                }],
            })
        }
    }

    fn agent_setup(
        vars: &[(&str, &str)],
    ) -> (
        axum::routing::RouterIntoService<Body>,
        Arc<FakeAgent>,
        tempfile::TempDir,
    ) {
        let (state, fake, dir) = setup(vars);
        let agent = Arc::new(FakeAgent::default());
        let state = AppState::with_agent(state.cfg.clone(), fake, agent.clone());
        let auth = BasicAuth::from_config(&state.cfg);
        (app(state, auth), agent, dir)
    }

    async fn send(
        svc: &axum::routing::RouterIntoService<Body>,
        method: &str,
        uri: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> (StatusCode, HeaderMap, Vec<u8>) {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "localhost:6080");
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let res = svc
            .clone()
            .oneshot(req.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let (parts, body) = res.into_parts();
        let body = axum::body::to_bytes(body, 1 << 24).await.unwrap();
        (parts.status, parts.headers, body.to_vec())
    }

    const JSON: (&str, &str) = ("content-type", "application/json");

    fn as_json(b: &[u8]) -> serde_json::Value {
        serde_json::from_slice(b).unwrap()
    }

    #[tokio::test]
    async fn agent_api_is_off_by_default() {
        let (svc, _, _d) = agent_setup(&[]);
        for (m, p) in [
            ("GET", "/api/screenshot"),
            ("GET", "/api/windows"),
            ("POST", "/api/input"),
            ("POST", "/api/mcp"),
        ] {
            assert_eq!(
                send(&svc, m, p, &[JSON], "{}").await.0,
                StatusCode::NOT_FOUND,
                "{p}"
            );
        }
    }

    #[tokio::test]
    async fn screenshot_endpoint() {
        let (svc, _, _d) = agent_setup(&[("AGENT_API", "true")]);
        let (status, h, body) = send(&svc, "GET", "/api/screenshot?max_width=1280", &[], "").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(h[header::CONTENT_TYPE], "image/png");
        assert_eq!(h["x-screen-width"], "1920");
        assert_eq!(h["x-screen-height"], "1080");
        let r = png::Decoder::new(std::io::Cursor::new(body))
            .read_info()
            .unwrap();
        assert_eq!((r.info().width, r.info().height), (1280, 720));
    }

    #[tokio::test]
    async fn input_endpoint() {
        let (svc, agent, _d) = agent_setup(&[("AGENT_API", "true")]);
        let ok = r#"{"actions":[{"type":"click","x":5,"y":6},{"type":"type","text":"中"}]}"#;
        let (status, _, body) = send(&svc, "POST", "/api/input", &[JSON], ok).await;
        assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        assert_eq!(agent.steps.lock().unwrap().len(), 4);

        // Invalid lists run nothing.
        let bad = r#"{"actions":[{"type":"click"},{"type":"key","keys":"ctrl+nosuchkey"}]}"#;
        let (status, _, body) = send(&svc, "POST", "/api/input", &[JSON], bad).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(
            as_json(&body)["errorMessage"]
                .as_str()
                .unwrap()
                .contains("nosuchkey")
        );
        let off = r#"{"actions":[{"type":"move","x":1920,"y":0}]}"#;
        assert_eq!(
            send(&svc, "POST", "/api/input", &[JSON], off).await.0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            send(&svc, "POST", "/api/input", &[JSON], "nope").await.0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(agent.steps.lock().unwrap().len(), 4);
    }

    #[tokio::test(start_paused = true)]
    async fn vnc_quiet_after_vnc_input() {
        let (state, _, _d) = setup(&[]);
        let t = tokio::time::Instant::now();
        state.vnc_quiet(VNC_QUIET).await;
        assert_eq!(t.elapsed(), Duration::ZERO);
        state.note_vnc_input();
        tokio::time::sleep(Duration::from_millis(20)).await;
        state.vnc_quiet(VNC_QUIET).await;
        assert_eq!(t.elapsed(), VNC_QUIET);
    }

    #[tokio::test]
    async fn windows_endpoint() {
        let (svc, _, _d) = agent_setup(&[("AGENT_API", "1")]);
        let (status, _, body) = send(&svc, "GET", "/api/windows", &[], "").await;
        assert_eq!(status, StatusCode::OK);
        let v = as_json(&body);
        assert_eq!(v["data"]["active"], 7);
        assert_eq!(v["data"]["windows"][0]["title"], "終端機");
    }

    #[tokio::test]
    async fn agent_guard() {
        let (svc, agent, _d) = agent_setup(&[
            ("AGENT_API", "true"),
            ("HTTP_PASSWORD", "pw"),
            ("RELATIVE_URL_ROOT", "approot"),
        ]);
        let enc = base64::engine::general_purpose::STANDARD.encode("root:pw");
        let auth = format!("Basic {enc}");
        let auth = ("authorization", auth.as_str());
        let body = r#"{"actions":[{"type":"click"}]}"#;
        let input = "/approot/api/input";
        assert_eq!(
            send(&svc, "POST", input, &[JSON], body).await.0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            send(
                &svc,
                "POST",
                input,
                &[JSON, auth, ("origin", "https://evil.example")],
                body
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            send(&svc, "POST", input, &[JSON, auth, ("origin", "null")], body)
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            send(
                &svc,
                "POST",
                input,
                &[auth, ("content-type", "text/plain")],
                body
            )
            .await
            .0,
            StatusCode::UNSUPPORTED_MEDIA_TYPE
        );
        assert!(agent.steps.lock().unwrap().is_empty());
        // The page itself may call the API.
        assert_eq!(
            send(
                &svc,
                "POST",
                input,
                &[JSON, auth, ("origin", "http://LOCALHOST:6080")],
                body
            )
            .await
            .0,
            StatusCode::OK
        );
        assert_eq!(agent.steps.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn type_api() {
        // Served without AGENT_API, behind the password and URL root.
        let (svc, agent, _d) =
            agent_setup(&[("HTTP_PASSWORD", "pw"), ("RELATIVE_URL_ROOT", "approot")]);
        let enc = base64::engine::general_purpose::STANDARD.encode("root:pw");
        let auth = format!("Basic {enc}");
        let auth = ("authorization", auth.as_str());
        let url = "/approot/api/type";
        let body = r#"{"text":"中a"}"#;
        assert_eq!(
            send(&svc, "POST", url, &[JSON], body).await.0,
            StatusCode::UNAUTHORIZED
        );
        for site in ["cross-site", "same-site"] {
            assert_eq!(
                send(
                    &svc,
                    "POST",
                    url,
                    &[JSON, auth, ("sec-fetch-site", site)],
                    body
                )
                .await
                .0,
                StatusCode::FORBIDDEN,
                "{site}"
            );
        }
        assert_eq!(
            send(
                &svc,
                "POST",
                url,
                &[auth, ("content-type", "text/plain")],
                body
            )
            .await
            .0,
            StatusCode::UNSUPPORTED_MEDIA_TYPE
        );
        let long = json!({ "text": "字".repeat(4097) }).to_string();
        for bad in ["{", r#"{"txt":"a"}"#, r#"{"text":1}"#, long.as_str()] {
            assert_eq!(
                send(&svc, "POST", url, &[JSON, auth], bad).await.0,
                StatusCode::BAD_REQUEST,
                "{bad:.20}"
            );
        }
        assert!(agent.steps.lock().unwrap().is_empty());
        let (status, _, b) = send(
            &svc,
            "POST",
            url,
            // Behind a reverse proxy Host may differ from Origin.
            &[
                JSON,
                auth,
                ("origin", "https://desk.example"),
                ("sec-fetch-site", "same-origin"),
            ],
            body,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(as_json(&b)["code"], 200);
        assert_eq!(
            *agent.steps.lock().unwrap(),
            vec![agent::Step::Text(vec![0x0100_4e2d, 0x61])]
        );
        let max = json!({ "text": "字".repeat(4096) }).to_string();
        assert_eq!(
            send(&svc, "POST", url, &[JSON, auth], &max).await.0,
            StatusCode::OK
        );
        // The agent API itself stays off.
        assert_eq!(
            send(&svc, "POST", "/approot/api/input", &[JSON, auth], "{}")
                .await
                .0,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn mcp_endpoint() {
        let (svc, agent, _d) = agent_setup(&[("AGENT_API", "true")]);
        let call = |body: serde_json::Value| {
            let svc = svc.clone();
            async move { send(&svc, "POST", "/api/mcp", &[JSON], &body.to_string()).await }
        };
        let (status, _, body) = call(json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                       "clientInfo": {"name": "t", "version": "0"}}
        }))
        .await;
        assert_eq!(status, StatusCode::OK);
        let v = as_json(&body);
        assert_eq!(v["id"], 1);
        assert_eq!(v["result"]["protocolVersion"], "2025-06-18");
        assert!(v["result"]["capabilities"]["tools"].is_object());

        let (status, _, body) =
            call(json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).await;
        assert_eq!(status, StatusCode::ACCEPTED);
        assert!(body.is_empty());

        let (_, _, body) = call(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).await;
        let names: Vec<String> = as_json(&body)["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            names,
            [
                "screenshot",
                "click",
                "move",
                "drag",
                "scroll",
                "key",
                "type",
                "list_windows"
            ]
        );

        let (_, _, body) = call(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": {"name": "screenshot", "arguments": {"max_width": 1024}}}))
        .await;
        let v = as_json(&body);
        let content = &v["result"]["content"];
        assert_eq!(content[0]["type"], "image");
        assert_eq!(content[1]["text"], "screen 1920x1080, image 1024x576");

        let (_, _, body) = call(json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call",
            "params": {"name": "click", "arguments": {"x": 3, "y": 4, "count": 2}}}))
        .await;
        assert_eq!(as_json(&body)["result"]["content"][0]["text"], "done");
        assert_eq!(agent.steps.lock().unwrap().len(), 5);

        // Tool failures are results, not protocol errors.
        let (_, _, body) = call(json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call",
            "params": {"name": "key", "arguments": {"keys": "hyper+x"}}}))
        .await;
        let v = as_json(&body);
        assert_eq!(v["result"]["isError"], true);
        assert!(
            v["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("hyper")
        );

        let (_, _, body) = call(json!({"jsonrpc": "2.0", "id": 6, "method": "tools/call",
            "params": {"name": "jump", "arguments": {}}}))
        .await;
        assert_eq!(as_json(&body)["error"]["code"], -32602);

        let (_, _, body) =
            call(json!({"jsonrpc": "2.0", "id": 7, "method": "resources/list"})).await;
        assert_eq!(as_json(&body)["error"]["code"], -32601);

        let (_, _, body) = call(json!({"jsonrpc": "2.0", "id": 8, "method": "tools/call",
            "params": {"name": "list_windows"}}))
        .await;
        assert_eq!(as_json(&body)["result"]["structuredContent"]["active"], 7);

        let (status, _, body) = send(&svc, "POST", "/api/mcp", &[JSON], "{oops").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(as_json(&body)["error"]["code"], -32700);

        assert_eq!(
            send(&svc, "GET", "/api/mcp", &[], "").await.0,
            StatusCode::METHOD_NOT_ALLOWED
        );
    }

    async fn post_upload(
        svc: &axum::routing::RouterIntoService<Body>,
        uri: &str,
        headers: &[(&str, &str)],
        body: &'static str,
    ) -> (StatusCode, serde_json::Value) {
        let mut req = Request::builder().method("POST").uri(uri);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let res = svc
            .clone()
            .oneshot(req.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    const OCTET: (&str, &str) = ("content-type", "application/octet-stream");

    fn upload_setup(
        vars: &[(&str, &str)],
    ) -> (Arc<AppState>, tempfile::TempDir, tempfile::TempDir) {
        let home = tempfile::tempdir().unwrap();
        let mut v = vars.to_vec();
        let dir = home.path().display().to_string();
        v.push(("VNCD_UPLOAD_DIR", &dir));
        let (state, _, d) = setup(&v);
        (state, home, d)
    }

    #[tokio::test]
    async fn upload_stores_in_home() {
        let (state, home, _d) = upload_setup(&[("RELATIVE_URL_ROOT", "approot")]);
        let svc = app(state, None);
        let (status, v) = post_upload(
            &svc,
            "/approot/api/upload?name=%E5%A0%B1%E5%91%8A%20notes.txt",
            &[OCTET, ("sec-fetch-site", "same-origin")],
            "hello",
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(v["data"]["name"], "報告 notes.txt");
        assert_eq!(
            std::fs::read_to_string(home.path().join("報告 notes.txt")).unwrap(),
            "hello"
        );
        let (_, v) = post_upload(
            &svc,
            "/api/upload?name=%E5%A0%B1%E5%91%8A%20notes.txt",
            &[OCTET],
            "again",
        )
        .await;
        assert_eq!(v["data"]["name"], "報告 notes (1).txt");
    }

    #[tokio::test]
    async fn upload_refusals() {
        let (state, home, _d) = upload_setup(&[]);
        let svc = app(state, None);
        type Case<'a> = (&'a str, &'a [(&'a str, &'a str)], StatusCode);
        let cases: &[Case] = &[
            (
                "/api/upload?name=..%2Fescape",
                &[OCTET],
                StatusCode::BAD_REQUEST,
            ),
            ("/api/upload", &[OCTET], StatusCode::BAD_REQUEST),
            ("/api/upload?name=..", &[OCTET], StatusCode::BAD_REQUEST),
            (
                "/api/upload?name=form.txt",
                &[("content-type", "text/plain")],
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
            ),
            (
                "/api/upload?name=bare.txt",
                &[],
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
            ),
            (
                "/api/upload?name=csrf.txt",
                &[OCTET, ("sec-fetch-site", "cross-site")],
                StatusCode::FORBIDDEN,
            ),
            (
                "/api/upload?name=sibling.txt",
                &[OCTET, ("sec-fetch-site", "same-site")],
                StatusCode::FORBIDDEN,
            ),
        ];
        for (uri, headers, want) in cases {
            let (status, v) = post_upload(&svc, uri, headers, "x").await;
            assert_eq!(status, *want, "{uri}");
            assert_eq!(v["code"], want.as_u16(), "{uri}");
        }
        assert_eq!(std::fs::read_dir(home.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn upload_requires_auth() {
        let (state, home, _d) = upload_setup(&[("HTTP_PASSWORD", "pw")]);
        let public = app(state.clone(), BasicAuth::from_config(&state.cfg));
        let (status, _) = post_upload(&public, "/api/upload?name=a.txt", &[OCTET], "x").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(std::fs::read_dir(home.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn upload_has_no_body_limit() {
        let (state, home, _d) = upload_setup(&[]);
        let svc = app(state, None);
        let big = vec![7u8; 3 << 20];
        let req = Request::builder()
            .method("POST")
            .uri("/api/upload?name=big.bin")
            .header(OCTET.0, OCTET.1)
            .body(Body::from(big))
            .unwrap();
        let res = svc.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            std::fs::metadata(home.path().join("big.bin"))
                .unwrap()
                .len(),
            3 << 20
        );
    }
}
