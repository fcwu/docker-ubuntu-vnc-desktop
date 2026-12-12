//! HTTP gateway: web client, API, VNC WebSocket bridge and FLV stream.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Json, Response};
use axum::routing::{any, get, post, put};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tower::{Layer, ServiceExt as _};
use tower_http::services::ServeDir;
use tower_http::set_header::SetResponseHeaderLayer;
use tracing::{info, warn};

use crate::activity::PAUSED;
use crate::agent::{self, Action, Bounds, InputRequest};
use crate::auth::{self, Auth, Guess, SessionEnd};
use crate::browser::{self, Browser};
use crate::clipboard::{self, ClipboardHub, Origin};
use crate::config::{Config, Resolution, VNC_PORT};
use crate::mcp::{self, InputGate};
use crate::record::{self, Who};
use crate::rfbclient;
use crate::state::{AppState, ResetOutcome};
use crate::upload;
use crate::vncinput;
use crate::wait;

pub const STATE_WAIT: Duration = Duration::from_secs(30);
pub const RESET_WAIT: Duration = Duration::from_secs(40);

#[derive(Clone)]
struct Ctx {
    state: Arc<AppState>,
    auth: Option<Arc<Auth>>,
    /// The VNC server `/websockify` bridges to, on 127.0.0.1.
    vnc_port: u16,
    browser: Arc<Browser>,
}

impl Ctx {
    /// The cookie path: the page root, under `RELATIVE_URL_ROOT`.
    fn cookie_path(&self) -> String {
        match &self.state.cfg.relative_url_root {
            Some(r) => format!("/{r}/"),
            None => "/".into(),
        }
    }
}

/// The web password guard, when `WEB_PASSWORD` is set.
pub fn web_auth(cfg: &Config) -> Option<Arc<Auth>> {
    cfg.web_password.as_deref().map(Auth::new)
}

const LOGIN_PAGE: &str = include_str!("login.html");

/// The client address of a request; unspecified when the listener did not
/// record it (tests).
fn peer_ip(req: &Request) -> IpAddr {
    req.extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip())
        .unwrap_or(IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED))
}

fn is_cross_site(headers: &HeaderMap) -> bool {
    headers
        .get("sec-fetch-site")
        .is_some_and(|v| v != "same-origin" && v != "none")
}

/// Let a request through with a live session or the password, and answer
/// everything else with 401: the login page for pages, nothing otherwise.
async fn require_access(State(auth): State<Arc<Auth>>, mut req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    if path == "/api/login" {
        return next.run(req).await;
    }
    let cookie = req
        .headers()
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|v| auth::session_cookie(v).map(str::to_string));
    if let Some(end) = cookie.and_then(|t| auth.use_session(&t)) {
        req.extensions_mut().insert(end);
        return next.run(req).await;
    }
    let password = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(auth::header_password)
        .or_else(|| {
            is_browser_path(&path)
                .then(|| url_token(req.uri()))
                .flatten()
                .map(String::into_bytes)
        });
    if let Some(pw) = password {
        match auth.guess(peer_ip(&req), &pw).await {
            Guess::Right => {
                req.extensions_mut().insert(SessionEnd::never());
                return next.run(req).await;
            }
            Guess::Wrong => {}
            Guess::Blocked => return StatusCode::TOO_MANY_REQUESTS.into_response(),
        }
    }
    let page = req.method() == axum::http::Method::GET
        && !path.starts_with("/api/")
        && path != "/websockify"
        && !is_browser_path(&path);
    if page {
        let mut res = (StatusCode::UNAUTHORIZED, Html(LOGIN_PAGE)).into_response();
        res.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        return res;
    }
    StatusCode::UNAUTHORIZED.into_response()
}

/// Paths of the Browser API, under `/api/browser` or at the root.
fn is_browser_path(p: &str) -> bool {
    let under = |prefix: &str| {
        p.strip_prefix(prefix)
            .is_some_and(|r| r.is_empty() || r.starts_with('/'))
    };
    under(browser::PREFIX) || under("/json") || p.starts_with("/devtools/")
}

/// The web password in a `token` query parameter. Only the Browser API
/// takes it, for CDP clients that cannot send headers.
fn url_token(uri: &axum::http::Uri) -> Option<String> {
    Query::<std::collections::HashMap<String, String>>::try_from_uri(uri)
        .ok()?
        .0
        .remove("token")
}

/// Ends a WebSocket when the session that opened it ends.
struct Ended(SessionEnd);

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for Ended {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _: &S,
    ) -> Result<Self, Self::Rejection> {
        Ok(Ended(
            parts
                .extensions
                .get::<SessionEnd>()
                .cloned()
                .unwrap_or_else(SessionEnd::never),
        ))
    }
}

#[derive(Deserialize)]
struct LoginBody {
    password: String,
}

async fn api_login(State(ctx): State<Ctx>, req: Request) -> Response {
    let Some(auth) = ctx.auth.clone() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if is_cross_site(req.headers()) {
        return (StatusCode::FORBIDDEN, "cross-site request").into_response();
    }
    if !is_json(req.headers()) {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    }
    let ip = peer_ip(&req);
    let secure = req
        .headers()
        .get("x-forwarded-proto")
        .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"https"));
    let Ok(body) = axum::body::to_bytes(req.into_body(), 64 * 1024).await else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(LoginBody { password }) = serde_json::from_slice(&body) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    match auth.guess(ip, password.as_bytes()).await {
        Guess::Right => {
            let token = auth.create_session();
            let cookie = auth::set_cookie(Some(&token), &ctx.cookie_path(), secure);
            (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response()
        }
        Guess::Wrong => {
            info!("login: wrong password from {ip}");
            StatusCode::UNAUTHORIZED.into_response()
        }
        Guess::Blocked => {
            warn!("login: too many wrong passwords from {ip}");
            StatusCode::TOO_MANY_REQUESTS.into_response()
        }
    }
}

async fn api_logout(State(ctx): State<Ctx>, headers: HeaderMap) -> Response {
    let Some(auth) = ctx.auth.clone() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if is_cross_site(&headers) {
        return (StatusCode::FORBIDDEN, "cross-site request").into_response();
    }
    for v in headers.get_all(header::COOKIE).iter() {
        if let Some(t) = v.to_str().ok().and_then(auth::session_cookie) {
            auth.end_session(t);
        }
    }
    let cookie = auth::set_cookie(None, &ctx.cookie_path(), false);
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response()
}

fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"))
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
    auth: Option<Arc<Auth>>,
) -> axum::routing::RouterIntoService<Body> {
    app_with_vnc(state, auth, VNC_PORT)
}

fn app_with_vnc(
    state: Arc<AppState>,
    auth: Option<Arc<Auth>>,
    vnc_port: u16,
) -> axum::routing::RouterIntoService<Body> {
    let browser = Browser::new(&state.cfg);
    app_with(state, auth, vnc_port, browser)
}

fn app_with(
    state: Arc<AppState>,
    auth: Option<Arc<Auth>>,
    vnc_port: u16,
    browser: Arc<Browser>,
) -> axum::routing::RouterIntoService<Body> {
    let ctx = Ctx {
        state: state.clone(),
        auth: auth.clone(),
        vnc_port,
        browser,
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
        .route("/api/wait", post(api_wait))
        .route("/api/mcp", post(api_mcp).get(mcp_get))
        .route("/api/browser", any(api_browser))
        .route("/api/browser/{*rest}", any(api_browser))
        // The same at the root, for CDP clients that drop the URL path.
        .route("/json", any(api_browser))
        .route("/json/{*rest}", any(api_browser))
        .route("/devtools/{*rest}", any(api_browser))
        .route_layer(middleware::from_fn_with_state(ctx.clone(), agent_guard));
    let type_route = Router::new()
        .route("/api/type", post(api_type))
        .route("/api/agent/pause", post(api_agent_pause))
        .route_layer(middleware::from_fn(type_guard));
    let mut router = Router::new()
        .merge(agent_routes)
        .merge(type_route)
        .route("/api/login", post(api_login))
        .route("/api/logout", post(api_logout))
        .route("/api/state", get(api_state))
        .route("/api/health", get(api_health))
        .route("/api/reset", get(api_reset))
        .route("/api/actions", get(api_actions))
        .route(
            "/api/record",
            get(api_record).merge(put(api_record_put).route_layer(middleware::from_fn(type_guard))),
        )
        .route("/api/actions/{file}", get(api_action_frame))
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
        router = router.layer(middleware::from_fn_with_state(a, require_access));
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
    Ended(end): Ended,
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
    ws.on_upgrade(move |ws| async move {
        tokio::select! {
            _ = webrtc_session(ws, webrtc, fixed, host) => {}
            _ = end.wait() => {}
        }
    })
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

async fn clipboard_ws(State(ctx): State<Ctx>, Ended(end): Ended, ws: WebSocketUpgrade) -> Response {
    let hub = ctx.state.clipboard.clone();
    // Room for JSON escaping; larger text is rejected after parsing.
    ws.max_message_size(8 * clipboard::MAX_TEXT_BYTES)
        .on_upgrade(move |ws| async move {
            tokio::select! {
                _ = clipboard_session(ws, hub) => {}
                _ = end.wait() => {}
            }
        })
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

/// Gate for the agent endpoints: off when `AGENT_API` is false, and closed to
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
        Ok(s) => {
            wait::SEEN.remember(&s.thumb);
            (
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
                .into_response()
        }
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

/// `POST /api/wait`: until the screen changes or settles.
async fn api_wait(State(ctx): State<Ctx>, body: axum::body::Bytes) -> Response {
    let req = match serde_json::from_slice(&body)
        .map_err(anyhow::Error::from)
        .and_then(wait::Request::parse)
    {
        Ok(r) => r,
        Err(e) => return api_error(StatusCode::BAD_REQUEST, &e),
    };
    let agent = ctx.state.agent.clone();
    match blocking(move || wait::run(agent.as_ref(), &wait::SEEN, &req)).await {
        Ok(a) => Json(json!({ "code": 200, "data": a.json() })).into_response(),
        Err(e) if e.is::<wait::BadRequest>() => api_error(StatusCode::BAD_REQUEST, &e),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

/// The answer to agent input while the person has paused the agents.
fn paused() -> Response {
    let status = StatusCode::LOCKED;
    (
        status,
        Json(json!({ "code": status.as_u16(), "errorMessage": PAUSED })),
    )
        .into_response()
}

#[derive(Deserialize)]
struct PauseRequest {
    paused: bool,
}

/// Pause or resume every agent's input, from the dock.
async fn api_agent_pause(State(ctx): State<Ctx>, body: axum::body::Bytes) -> Response {
    let req: PauseRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => return api_error(StatusCode::BAD_REQUEST, &e.into()),
    };
    ctx.state.set_agent_paused(req.paused);
    Json(json!({ "code": 200, "data": { "agentPaused": ctx.state.paused() } })).into_response()
}

async fn api_input(State(ctx): State<Ctx>, body: axum::body::Bytes) -> Response {
    if ctx.state.paused() {
        return paused();
    }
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
    let recorder = &ctx.state.recorder;
    let inputs = record::agent_inputs(
        &req.actions,
        req.note.as_deref(),
        recorder.text(),
        record::now_ms(),
    );
    recorder.agent_input(inputs).await;
    match blocking(move || agent.run(&steps)).await {
        Ok(()) => {
            ctx.state.acted(&req.actions);
            Json(json!({ "code": 200 })).into_response()
        }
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
/// password. A request without `X-Vncd-Client: page` comes from an agent:
/// it is refused while paused and shows in the dock.
async fn api_type(State(ctx): State<Ctx>, headers: HeaderMap, body: axum::body::Bytes) -> Response {
    let from_agent = headers.get("x-vncd-client").is_none_or(|v| v != "page");
    if from_agent && ctx.state.paused() {
        return paused();
    }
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
        let typed = from_agent.then(|| Action::Type {
            text: req.text.clone(),
        });
        let recorder = &ctx.state.recorder;
        let who = if from_agent { Who::Agent } else { Who::Person };
        let input = record::typed(who, &req.text, recorder.text(), record::now_ms());
        if from_agent {
            // Like `/api/input`: the before frame is taken first.
            recorder.agent_input(vec![input.clone()]).await;
        }
        let agent = ctx.state.agent.clone();
        let text = req.text.clone();
        if let Err(e) = blocking(move || agent.type_text(syms, &text)).await {
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, &e);
        }
        if let Some(t) = typed {
            ctx.state.acted(&[t]);
        } else {
            recorder.person_input(vec![input]);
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

#[derive(Deserialize)]
struct ActionsQuery {
    #[serde(default)]
    since: u64,
}

/// `GET /api/actions`: the action log.
async fn api_actions(State(ctx): State<Ctx>, Query(q): Query<ActionsQuery>) -> Response {
    let mut v = json!({ "code": 200 });
    v["data"] = ctx.state.recorder.list(q.since);
    ([(header::CACHE_CONTROL, "no-store")], Json(v)).into_response()
}

/// `GET /api/record`: the recording mode.
async fn api_record(State(ctx): State<Ctx>) -> Response {
    Json(json!({ "code": 200, "data": { "mode": ctx.state.recorder.mode() } })).into_response()
}

#[derive(Deserialize)]
struct RecordRequest {
    mode: record::Mode,
}

/// `PUT /api/record`: change the recording mode. Deliberately not an MCP
/// tool, so an agent cannot turn off the record of its own actions.
async fn api_record_put(State(ctx): State<Ctx>, body: axum::body::Bytes) -> Response {
    let req: RecordRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => return api_error(StatusCode::BAD_REQUEST, &e.into()),
    };
    if ctx.state.recorder.set_mode(req.mode) {
        ctx.state.notify();
    }
    api_record(State(ctx)).await
}

/// `GET /api/actions/<seq>.jpg`: a recorded frame.
async fn api_action_frame(
    State(ctx): State<Ctx>,
    axum::extract::Path(file): axum::extract::Path<String>,
) -> Response {
    let jpg = file
        .strip_suffix(".jpg")
        .and_then(|s| s.parse::<u64>().ok())
        .and_then(|seq| ctx.state.recorder.jpg(seq));
    match jpg {
        Some(j) => (
            [
                (header::CONTENT_TYPE, "image/jpeg"),
                // A sequence number never names another frame.
                (header::CACHE_CONTROL, "private, max-age=86400, immutable"),
            ],
            j.to_vec(),
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn api_mcp(State(ctx): State<Ctx>, body: axum::body::Bytes) -> Response {
    match mcp::handle(ctx.state.clone(), &body).await {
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

/// `/api/browser/...`: Chromium's DevTools endpoint, for agents.
async fn api_browser(State(ctx): State<Ctx>, Ended(end): Ended, req: Request) -> Response {
    let recorder = ctx.state.recorder.clone();
    let path = req.uri().path().to_string();
    // Recorded once the WebSocket is open; the guard records the end.
    let on_open: browser::OnOpen = Box::new(move || {
        recorder.event(format!("Browser API client connected: {path}"));
        Box::new(BrowserClient { recorder, path })
    });
    browser::proxy(&ctx.browser, &ctx.state.cfg, req, end, Some(on_open)).await
}

struct BrowserClient {
    recorder: Arc<record::Recorder>,
    path: String,
}

impl Drop for BrowserClient {
    fn drop(&mut self) {
        self.recorder
            .event(format!("Browser API client disconnected: {}", self.path));
    }
}

async fn websockify(State(ctx): State<Ctx>, Ended(end): Ended, ws: WebSocketUpgrade) -> Response {
    ws.protocols(["binary"]).on_upgrade(move |ws| async move {
        tokio::select! {
            _ = bridge(ws, ctx.state, ctx.vnc_port) => {}
            _ = end.wait() => {}
        }
    })
}

/// Read `n` bytes of RFB from the browser, keeping any surplus in `buf`.
async fn ws_read(ws: &mut WebSocket, buf: &mut Vec<u8>, n: usize) -> Option<Vec<u8>> {
    while buf.len() < n {
        match ws.recv().await {
            Some(Ok(Message::Binary(b))) => buf.extend_from_slice(&b),
            Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return None,
            Some(Ok(_)) => {}
        }
    }
    Some(buf.drain(..n).collect())
}

/// Authenticate to the VNC server, then tell the browser it needs no
/// authentication. Returns the browser bytes read past the handshake.
async fn bridge_handshake(
    ws: &mut WebSocket,
    tcp: &mut TcpStream,
    state: &AppState,
) -> Option<Vec<u8>> {
    let cfg = &state.cfg;
    let server = tokio::time::timeout(
        Duration::from_secs(10),
        rfbclient::authenticate(tcp, &cfg.user, cfg.vnc_password.as_deref()),
    )
    .await
    .unwrap_or_else(|_| Err(anyhow::anyhow!("the VNC server did not answer")));
    let bin = |b: &[u8]| Message::Binary(b.to_vec().into());
    ws.send(bin(rfbclient::VERSION)).await.ok()?;
    let mut buf = Vec::new();
    let version = ws_read(ws, &mut buf, 12).await?;
    if let Err(e) = rfbclient::check_browser_version(&version) {
        warn!("websockify: {e}");
        return None;
    }
    if let Err(e) = server {
        warn!("websockify: {e:#}");
        let reason = format!("vncd could not log in to the VNC server: {e:#}");
        let _ = ws.send(bin(&rfbclient::browser_failure(&reason))).await;
        let _ = ws.send(Message::Close(None)).await;
        return None;
    }
    ws.send(bin(&rfbclient::browser_security())).await.ok()?;
    let choice = ws_read(ws, &mut buf, 1).await?;
    if let Err(e) = rfbclient::check_browser_choice(choice[0]) {
        warn!("websockify: {e}");
        return None;
    }
    ws.send(bin(&[0, 0, 0, 0])).await.ok()?;
    Some(buf)
}

async fn bridge(mut ws: WebSocket, state: Arc<AppState>, vnc_port: u16) {
    let mut tcp = match TcpStream::connect(("127.0.0.1", vnc_port)).await {
        Ok(t) => t,
        Err(e) => {
            warn!("websockify: cannot connect to VNC server: {e}");
            return;
        }
    };
    let _ = tcp.set_nodelay(true);
    let Some(rest) = bridge_handshake(&mut ws, &mut tcp, &state).await else {
        return;
    };
    if !rest.is_empty() && tcp.write_all(&rest).await.is_err() {
        return;
    }
    let recorder = state.recorder.clone();
    // Followed in every mode: `/api/record` can turn recording on later.
    let mut follower = Some(vncinput::Follower::new());
    let mut translator = vncinput::Translator::new(recorder.text());
    let mut watch = |b: &[u8]| {
        if let Some(f) = follower.as_mut().filter(|f| f.following()) {
            let now = record::now_ms();
            let inputs: Vec<_> = f
                .feed(b)
                .into_iter()
                .filter_map(|e| translator.input(e, now))
                .collect();
            recorder.person_input(inputs);
        }
    };
    watch(&rest);
    let (mut tcp_rd, mut tcp_wr) = tcp.into_split();
    let (mut ws_tx, mut ws_rx) = ws.split();
    let up = async {
        while let Some(Ok(msg)) = ws_rx.next().await {
            match msg {
                Message::Binary(b) => {
                    state.note_vnc_input();
                    watch(&b);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Desktop;
    use base64::Engine;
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

    async fn call(
        svc: &axum::routing::RouterIntoService<Body>,
        req: axum::http::request::Builder,
        body: &str,
    ) -> (StatusCode, HeaderMap, String) {
        let res = svc
            .clone()
            .oneshot(req.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let (status, headers) = (res.status(), res.headers().clone());
        let body = axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap();
        (status, headers, String::from_utf8_lossy(&body).into_owned())
    }

    fn login(password: &str) -> (axum::http::request::Builder, String) {
        (
            Request::builder()
                .method("POST")
                .uri("/api/login")
                .header(header::CONTENT_TYPE, "application/json"),
            json!({ "password": password }).to_string(),
        )
    }

    /// Log in and return the `Cookie` header for the new session.
    async fn session(svc: &axum::routing::RouterIntoService<Body>, password: &str) -> String {
        let (req, body) = login(password);
        let (status, headers, _) = call(svc, req, &body).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let c = headers[header::SET_COOKIE].to_str().unwrap();
        c.split(';').next().unwrap().to_string()
    }

    fn with_cookie(uri: &str, cookie: &str) -> axum::http::request::Builder {
        Request::builder().uri(uri).header(header::COOKIE, cookie)
    }

    #[tokio::test]
    async fn web_password_guards_everything() {
        let (state, _, _d) = setup(&[("WEB_PASSWORD", "pw"), ("AGENT_API", "true")]);
        let public = app(state.clone(), web_auth(&state.cfg));
        // Pages get the login page, without the browser's basic-auth popup.
        let (status, headers, body) = call(&public, Request::builder().uri("/"), "").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert!(
            body.contains("DeskDuet") && body.contains("password"),
            "{body}"
        );
        assert!(headers.get(header::WWW_AUTHENTICATE).is_none());
        for path in ["/api/state", "/websockify", "/api/clipboard"] {
            let (status, headers, body) = call(&public, Request::builder().uri(path), "").await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
            assert!(body.is_empty(), "{path}");
            assert!(headers.get(header::WWW_AUTHENTICATE).is_none());
        }
        for (path, ty) in [
            ("/api/mcp", "application/json"),
            ("/api/upload?name=x", "application/octet-stream"),
        ] {
            let req = Request::builder()
                .method("POST")
                .uri(path)
                .header(header::CONTENT_TYPE, ty);
            assert_eq!(
                call(&public, req, "{}").await.0,
                StatusCode::UNAUTHORIZED,
                "{path}"
            );
        }
        // The password itself: bearer, or basic with any user name.
        let bearer = Request::builder()
            .uri("/api/state?id=-1")
            .header(header::AUTHORIZATION, "Bearer pw");
        let (status, headers, _) = call(&public, bearer, "").await;
        assert_eq!(status, StatusCode::OK);
        assert!(headers.get(header::SET_COOKIE).is_none());
        assert_eq!(get(&public, "/", Some("anyone:pw")).await.0, StatusCode::OK);
        let internal = app(state, None);
        assert_eq!(
            get(&internal, "/api/health", None).await,
            (StatusCode::OK, "success".into())
        );
    }

    #[tokio::test(start_paused = true)]
    async fn wrong_password_in_a_header() {
        let (state, _, _d) = setup(&[("WEB_PASSWORD", "pw")]);
        let public = app(state.clone(), web_auth(&state.cfg));
        let t = tokio::time::Instant::now();
        assert_eq!(
            get(&public, "/api/state", Some("root:no")).await.0,
            StatusCode::UNAUTHORIZED
        );
        assert!(t.elapsed() >= auth::FAILURE_DELAY);
    }

    #[tokio::test]
    async fn login_sets_a_session_cookie() {
        let (state, _, _d) = setup(&[("WEB_PASSWORD", "pw"), ("RELATIVE_URL_ROOT", "desk")]);
        let public = app(state.clone(), web_auth(&state.cfg));
        let (req, body) = login("pw");
        let req = req
            .uri("/desk/api/login")
            .header("x-forwarded-proto", "https");
        let (status, headers, _) = call(&public, req, &body).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let c = headers[header::SET_COOKIE].to_str().unwrap();
        for part in [
            "deskduet_session=",
            "Path=/desk/",
            "Max-Age=604800",
            "HttpOnly",
            "SameSite=Strict",
            "Secure",
        ] {
            assert!(c.contains(part), "{c}");
        }
        let cookie = c.split(';').next().unwrap();
        let (status, _, _) = call(&public, with_cookie("/desk/api/state?id=-1", cookie), "").await;
        assert_eq!(status, StatusCode::OK);
        let (status, _, body) = call(&public, with_cookie("/desk/", cookie), "").await;
        assert_eq!(
            (status, body.as_str()),
            (StatusCode::OK, "<html>client</html>")
        );
        // Plain HTTP: no Secure.
        let (req, body) = login("pw");
        let (_, headers, _) = call(&public, req, &body).await;
        assert!(
            !headers[header::SET_COOKIE]
                .to_str()
                .unwrap()
                .contains("Secure")
        );
        // An unknown token is no session.
        let (status, _, _) = call(
            &public,
            with_cookie("/api/state", "deskduet_session=forged"),
            "",
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test(start_paused = true)]
    async fn login_refusals() {
        let (state, _, _d) = setup(&[("WEB_PASSWORD", "pw")]);
        let public = app(state.clone(), web_auth(&state.cfg));
        let (req, body) = login("wrong");
        let (status, headers, _) = call(&public, req, &body).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert!(headers.get(header::SET_COOKIE).is_none());
        let (_, body) = login("pw");
        let plain = Request::builder()
            .method("POST")
            .uri("/api/login")
            .header(header::CONTENT_TYPE, "text/plain");
        assert_eq!(
            call(&public, plain, &body).await.0,
            StatusCode::UNSUPPORTED_MEDIA_TYPE
        );
        let (req, body) = login("pw");
        let req = req.header("sec-fetch-site", "cross-site");
        assert_eq!(call(&public, req, &body).await.0, StatusCode::FORBIDDEN);
        let (req, body) = login("pw");
        let req = req.header("sec-fetch-site", "same-origin");
        assert_eq!(call(&public, req, &body).await.0, StatusCode::NO_CONTENT);
        // Without a web password there is nothing to log in to.
        let (state, _, _d2) = setup(&[]);
        let (req, body) = login("pw");
        assert_eq!(
            call(&app(state, None), req, &body).await.0,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test(start_paused = true)]
    async fn too_many_wrong_passwords() {
        let (state, _, _d) = setup(&[("WEB_PASSWORD", "pw")]);
        let public = app(state.clone(), web_auth(&state.cfg));
        for _ in 0..auth::FAILURE_LIMIT {
            let (req, body) = login("wrong");
            assert_eq!(call(&public, req, &body).await.0, StatusCode::UNAUTHORIZED);
        }
        let (req, body) = login("pw");
        assert_eq!(
            call(&public, req, &body).await.0,
            StatusCode::TOO_MANY_REQUESTS
        );
        let bearer = Request::builder()
            .uri("/api/state?id=-1")
            .header(header::AUTHORIZATION, "Bearer pw");
        assert_eq!(
            call(&public, bearer, "").await.0,
            StatusCode::TOO_MANY_REQUESTS
        );
    }

    #[tokio::test]
    async fn logout_ends_the_session_and_its_sockets() {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        let (state, _, _d) = setup(&[("WEB_PASSWORD", "pw")]);
        let public = app(state.clone(), web_auth(&state.cfg));
        let cookie = session(&public, "pw").await;
        let addr = serve(public.clone()).await;
        let mut req = format!("ws://{addr}/api/clipboard")
            .into_client_request()
            .unwrap();
        req.headers_mut()
            .insert(header::COOKIE, cookie.parse().unwrap());
        let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
        let mut ws = tokio_tungstenite::client_async(req, tcp).await.unwrap().0;
        assert_eq!(ws_next(&mut ws).await["initial"], true);

        let out = Request::builder()
            .method("POST")
            .uri("/api/logout")
            .header(header::COOKIE, &cookie);
        let (status, headers, _) = call(&public, out, "").await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert!(
            headers[header::SET_COOKIE]
                .to_str()
                .unwrap()
                .contains("Max-Age=0")
        );
        // The open socket closes and the cookie no longer works.
        let closed = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match ws.next().await {
                    None | Some(Err(_)) => break,
                    Some(Ok(m)) if m.is_close() => break,
                    Some(Ok(_)) => {}
                }
            }
        })
        .await;
        assert!(closed.is_ok(), "socket still open after log out");
        let (status, _, _) = call(&public, with_cookie("/api/state", &cookie), "").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        // Log out refuses cross-site requests.
        let cookie = session(&public, "pw").await;
        let out = Request::builder()
            .method("POST")
            .uri("/api/logout")
            .header(header::COOKIE, &cookie)
            .header("sec-fetch-site", "cross-site");
        assert_eq!(call(&public, out, "").await.0, StatusCode::FORBIDDEN);
    }

    /// A stand-in for Chromium's DevTools server: `/json/version` names a
    /// browser WebSocket on its own address, `PUT /json/new` echoes its
    /// query, and the WebSocket echoes text. It records the request headers.
    async fn fake_devtools() -> (u16, Arc<Mutex<Vec<HeaderMap>>>) {
        let seen: Arc<Mutex<Vec<HeaderMap>>> = Arc::default();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let record = seen.clone();
        let fake = Router::new()
            .route(
                "/json/version",
                axum::routing::get(move || async move {
                    Json(json!({
                        "Browser": "Chrome/156",
                        "webSocketDebuggerUrl": format!("ws://127.0.0.1:{port}/devtools/browser/b1")
                    }))
                }),
            )
            .route(
                "/json/new",
                axum::routing::put(|uri: Uri| async move { Json(json!({ "query": uri.query() })) }),
            )
            .route(
                "/devtools/browser/b1",
                axum::routing::get(|ws: WebSocketUpgrade| async move {
                    ws.on_upgrade(|mut ws| async move {
                        while let Some(Ok(m)) = ws.recv().await {
                            if let Message::Text(t) = m {
                                let _ = ws.send(Message::Text(format!("echo {t}").into())).await;
                            }
                        }
                    })
                }),
            )
            .layer(middleware::from_fn(move |req: Request, next: Next| {
                let record = record.clone();
                async move {
                    record.lock().unwrap().push(req.headers().clone());
                    next.run(req).await
                }
            }));
        tokio::spawn(async move { axum::serve(l, fake).await.unwrap() });
        (port, seen)
    }

    fn browser_app(
        vars: &[(&str, &str)],
        port: u16,
    ) -> (axum::routing::RouterIntoService<Body>, tempfile::TempDir) {
        let (state, _, dir) = setup(vars);
        let auth = web_auth(&state.cfg);
        let b = Browser::with(port, None, Duration::from_millis(300));
        (app_with(state, auth, VNC_PORT, b), dir)
    }

    #[tokio::test]
    async fn browser_api_forwards_devtools_requests() {
        let (port, seen) = fake_devtools().await;
        let (svc, _d) = browser_app(&[("AGENT_API", "true"), ("WEB_PASSWORD", "pw")], port);
        let req = Request::builder()
            .uri("/api/browser/json/version")
            .header(header::HOST, "localhost:6080")
            .header(header::AUTHORIZATION, "Bearer pw")
            .header(header::COOKIE, "a=b");
        let (status, _, body) = call(&svc, req, "").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["Browser"], "Chrome/156");
        assert_eq!(
            v["webSocketDebuggerUrl"],
            "ws://localhost:6080/api/browser/devtools/browser/b1"
        );
        let h = seen.lock().unwrap()[0].clone();
        assert_eq!(h[header::HOST], format!("127.0.0.1:{port}").as_str());
        assert!(h.get(header::AUTHORIZATION).is_none());
        assert!(h.get(header::COOKIE).is_none());
        assert!(h.get(header::ORIGIN).is_none());
        // Other methods and the query string pass through.
        let req = Request::builder()
            .method("PUT")
            .uri("/api/browser/json/new?about:blank")
            .header(header::AUTHORIZATION, "Bearer pw");
        let (status, _, body) = call(&svc, req, "").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body.contains("about:blank"), "{body}");
    }

    #[tokio::test]
    async fn browser_api_behind_a_tls_proxy_and_url_root() {
        let (port, _) = fake_devtools().await;
        let (svc, _d) = browser_app(
            &[("AGENT_API", "true"), ("RELATIVE_URL_ROOT", "desk")],
            port,
        );
        let req = Request::builder()
            .uri("/desk/api/browser/json/version")
            .header(header::HOST, "example.com")
            .header("x-forwarded-proto", "https");
        let (status, _, body) = call(&svc, req, "").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(
            body.contains("\"wss://example.com/desk/api/browser/devtools/browser/b1\""),
            "{body}"
        );
    }

    #[tokio::test]
    async fn browser_api_refusals() {
        let (port, seen) = fake_devtools().await;
        let version = || Request::builder().uri("/api/browser/json/version");
        let (off, _d1) = browser_app(&[("AGENT_API", "false"), ("WEB_PASSWORD", "pw")], port);
        let req = version().header(header::AUTHORIZATION, "Bearer pw");
        assert_eq!(call(&off, req, "").await.0, StatusCode::NOT_FOUND);
        let (on, _d2) = browser_app(&[("AGENT_API", "true"), ("WEB_PASSWORD", "pw")], port);
        assert_eq!(call(&on, version(), "").await.0, StatusCode::UNAUTHORIZED);
        let req = version()
            .header(header::AUTHORIZATION, "Bearer pw")
            .header(header::HOST, "localhost:6080")
            .header(header::ORIGIN, "https://evil.example");
        assert_eq!(call(&on, req, "").await.0, StatusCode::FORBIDDEN);
        assert!(
            seen.lock().unwrap().is_empty(),
            "a refused request reached Chromium"
        );
        // Nothing listens and nothing can be started.
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let closed = l.local_addr().unwrap().port();
        drop(l);
        let (none, _d3) = browser_app(&[("AGENT_API", "true")], closed);
        let (status, _, body) = call(&none, version(), "").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body.contains("DevTools port"), "{body}");
    }

    #[tokio::test]
    async fn browser_api_at_the_root() {
        use tokio_tungstenite::tungstenite::Message as M;
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        let (port, seen) = fake_devtools().await;
        let (svc, _d) = browser_app(&[("AGENT_API", "true"), ("WEB_PASSWORD", "pw")], port);
        let req = Request::builder()
            .uri("/json/version")
            .header(header::HOST, "localhost:6080")
            .header(header::AUTHORIZATION, "Bearer pw");
        let (status, _, body) = call(&svc, req, "").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            v["webSocketDebuggerUrl"],
            "ws://localhost:6080/api/browser/devtools/browser/b1"
        );
        let req = Request::builder()
            .method("PUT")
            .uri("/json/new?about:blank")
            .header(header::AUTHORIZATION, "Bearer pw");
        let (status, _, body) = call(&svc, req, "").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body.contains("about:blank"), "{body}");
        let before = seen.lock().unwrap().len();
        let bare = Request::builder().uri("/json/version");
        assert_eq!(call(&svc, bare, "").await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(seen.lock().unwrap().len(), before);

        let addr = serve(svc.clone()).await;
        let mut req = format!("ws://{addr}/devtools/browser/b1")
            .into_client_request()
            .unwrap();
        req.headers_mut()
            .insert(header::AUTHORIZATION, "Bearer pw".parse().unwrap());
        let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
        let mut ws = tokio_tungstenite::client_async(req, tcp).await.unwrap().0;
        ws.send(M::Text("hi".into())).await.unwrap();
        let m = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(m, M::Text("echo hi".into()));

        let (off, _d2) = browser_app(&[("AGENT_API", "false")], port);
        let req = Request::builder().uri("/json/version");
        assert_eq!(call(&off, req, "").await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn browser_api_takes_the_password_as_token() {
        use tokio_tungstenite::tungstenite::Message as M;
        let (port, _) = fake_devtools().await;
        let (svc, _d) = browser_app(&[("AGENT_API", "true"), ("WEB_PASSWORD", "pw")], port);
        // The token never reaches Chromium.
        let req = Request::builder()
            .method("PUT")
            .uri("/api/browser/json/new?about:blank&token=pw");
        let (status, _, body) = call(&svc, req, "").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["query"], "about:blank");
        let wrong = Request::builder().uri("/json/version?token=nope");
        assert_eq!(call(&svc, wrong, "").await.0, StatusCode::UNAUTHORIZED);
        // Other paths do not take it.
        let other = Request::builder().uri("/api/state?token=pw");
        assert_eq!(call(&svc, other, "").await.0, StatusCode::UNAUTHORIZED);
        let page = Request::builder().uri("/?token=pw");
        assert_eq!(call(&svc, page, "").await.0, StatusCode::UNAUTHORIZED);

        let addr = serve(svc.clone()).await;
        let url = format!("ws://{addr}/devtools/browser/b1?token=pw");
        let mut ws = tokio_tungstenite::connect_async(url).await.unwrap().0;
        ws.send(M::Text("hi".into())).await.unwrap();
        let m = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(m, M::Text("echo hi".into()));
    }

    #[tokio::test]
    async fn browser_api_websocket_ends_with_the_session() {
        use tokio_tungstenite::tungstenite::Message as M;
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        let (port, _) = fake_devtools().await;
        let (svc, _d) = browser_app(&[("AGENT_API", "true"), ("WEB_PASSWORD", "pw")], port);
        let cookie = session(&svc, "pw").await;
        let addr = serve(svc.clone()).await;
        let mut req = format!("ws://{addr}/api/browser/devtools/browser/b1")
            .into_client_request()
            .unwrap();
        req.headers_mut()
            .insert(header::COOKIE, cookie.parse().unwrap());
        let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
        let mut ws = tokio_tungstenite::client_async(req, tcp).await.unwrap().0;
        ws.send(M::Text("hi".into())).await.unwrap();
        let m = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(m, M::Text("echo hi".into()));
        let out = Request::builder()
            .method("POST")
            .uri("/api/logout")
            .header(header::COOKIE, &cookie);
        assert_eq!(call(&svc, out, "").await.0, StatusCode::NO_CONTENT);
        let closed = tokio::time::timeout(Duration::from_secs(5), async {
            while let Some(Ok(_)) = ws.next().await {}
        })
        .await;
        assert!(closed.is_ok(), "browser socket still open after log out");
    }

    /// A VNC server with VNC authentication that, once in, sends `INIT`
    /// after reading the client's one-byte ClientInit.
    async fn fake_vnc(password: &'static str) -> (u16, tokio::task::JoinHandle<Option<u8>>) {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let h = tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            s.write_all(b"RFB 003.008\n").await.unwrap();
            let mut v = [0u8; 12];
            s.read_exact(&mut v).await.unwrap();
            s.write_all(&[1, 2]).await.unwrap();
            assert_eq!(s.read_u8().await.unwrap(), 2);
            let challenge = *b"0123456789abcdef";
            s.write_all(&challenge).await.unwrap();
            let mut r = [0u8; 16];
            s.read_exact(&mut r).await.unwrap();
            if r != crate::rfb::vnc_response(password, &challenge) {
                s.write_all(&[0, 0, 0, 1, 0, 0, 0, 2, b'n', b'o'])
                    .await
                    .unwrap();
                return None;
            }
            s.write_all(&[0, 0, 0, 0]).await.unwrap();
            let shared = s.read_u8().await.unwrap();
            s.write_all(b"INIT").await.unwrap();
            Some(shared)
        });
        (port, h)
    }

    async fn ws_bytes(ws: &mut Ws, n: usize) -> Vec<u8> {
        use tokio_tungstenite::tungstenite::Message as M;
        let mut out = Vec::new();
        while out.len() < n {
            let m = tokio::time::timeout(Duration::from_secs(5), ws.next())
                .await
                .expect("bytes in time")
                .unwrap()
                .unwrap();
            if let M::Binary(b) = m {
                out.extend_from_slice(&b);
            }
        }
        out
    }

    async fn ws_bin(ws: &mut Ws, b: &[u8]) {
        ws.send(tokio_tungstenite::tungstenite::Message::Binary(
            b.to_vec().into(),
        ))
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn bridge_logs_in_to_the_vnc_server() {
        let (port, server) = fake_vnc("secret").await;
        let (state, _, _d) = setup(&[("VNC_PASSWORD", "secret")]);
        let addr = serve(app_with_vnc(state, None, port)).await;
        let mut ws = ws_connect(addr, "/websockify").await;
        assert_eq!(ws_bytes(&mut ws, 12).await, b"RFB 003.008\n");
        ws_bin(&mut ws, b"RFB 003.008\n").await;
        // The browser is offered only None and never sees a challenge.
        assert_eq!(ws_bytes(&mut ws, 2).await, [1, 1]);
        ws_bin(&mut ws, &[1]).await;
        assert_eq!(ws_bytes(&mut ws, 4).await, [0, 0, 0, 0]);
        ws_bin(&mut ws, &[1]).await;
        assert_eq!(ws_bytes(&mut ws, 4).await, b"INIT");
        assert_eq!(server.await.unwrap(), Some(1));
    }

    #[tokio::test]
    async fn bridge_reports_a_failed_vnc_login() {
        let (port, server) = fake_vnc("secret").await;
        let (state, _, _d) = setup(&[("VNC_PASSWORD", "other")]);
        let addr = serve(app_with_vnc(state, None, port)).await;
        let mut ws = ws_connect(addr, "/websockify").await;
        assert_eq!(ws_bytes(&mut ws, 12).await, b"RFB 003.008\n");
        ws_bin(&mut ws, b"RFB 003.008\n").await;
        let msg = ws_bytes(&mut ws, 5).await;
        assert_eq!(msg[0], 0, "no security types");
        let n = u32::from_be_bytes(msg[1..5].try_into().unwrap()) as usize;
        assert_eq!(msg.len(), 5 + n);
        let reason = String::from_utf8(msg[5..].to_vec()).unwrap();
        assert!(reason.contains("VNC server"), "{reason}");
        assert_eq!(server.await.unwrap(), None);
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

        let (state, _d4) = labwc_with_webrtc(&[("WEB_PASSWORD", "pw")]);
        let public = app(state.clone(), web_auth(&state.cfg));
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
        let (x11, _f, _d2) = setup(&[("PATH", &path)]);
        let c = x11.snapshot().config;
        assert!(!c.webrtc_available);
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
    async fn web_password_flag() {
        async fn config(vars: &[(&str, &str)]) -> serde_json::Value {
            let (state, _fake, _d) = setup(vars);
            let (_, body) = get(&app(state, None), "/api/state?id=-1", None).await;
            serde_json::from_str::<serde_json::Value>(&body).unwrap()["data"]["config"].clone()
        }
        let labwc = [
            ("VNCD_DESKTOP", "labwc"),
            ("USER", "doro"),
            ("VNC_PASSWORD", "pw"),
        ];
        let c = config(&labwc).await;
        assert!(c.get("vncUsername").is_none());
        assert_eq!(c["webPassword"], false);
        assert_eq!(config(&[("WEB_PASSWORD", "x")]).await["webPassword"], true);
        assert_eq!(config(&[("WEB_PASSWORD", "x")]).await["webPassword"], true);
    }

    #[tokio::test]
    async fn no_video_stream() {
        // Video and sound come from WebRTC in the Wayland flavors only.
        let (state, _fake, _d) = setup(&[]);
        let svc = app(state, None);
        let (_, body) = get(&svc, "/api/state?id=-1&video=true", None).await;
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert!(v["data"]["config"].get("videoAvailable").is_none());
        assert_eq!(
            get(&svc, "/api/live.flv", None).await.0,
            StatusCode::NOT_FOUND
        );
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
        let (state, _, _d) = setup(&[("WEB_PASSWORD", "pw")]);
        let public = app(state.clone(), web_auth(&state.cfg));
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
        fn picture(&self) -> anyhow::Result<agent::Picture> {
            Ok(agent::Picture {
                width: 1920,
                height: 1080,
                rgb: vec![200; 1920 * 1080 * 3],
            })
        }
        fn watch(&self) -> anyhow::Result<Box<dyn agent::Watch>> {
            // A still screen.
            let still = agent::Picture {
                width: 1920,
                height: 1080,
                rgb: vec![200; 1920 * 1080 * 3],
            };
            Ok(Box::new(crate::wait::tests::Script::new(vec![(0, still)])))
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
        let auth = web_auth(&state.cfg);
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
    async fn agent_api_can_be_turned_off() {
        let (svc, _, _d) = agent_setup(&[("AGENT_API", "false")]);
        for (m, p) in [
            ("GET", "/api/screenshot"),
            ("GET", "/api/windows"),
            ("POST", "/api/input"),
            ("POST", "/api/mcp"),
            ("POST", "/api/wait"),
        ] {
            assert_eq!(
                send(&svc, m, p, &[JSON], "{}").await.0,
                StatusCode::NOT_FOUND,
                "{p}"
            );
        }
    }

    #[tokio::test]
    async fn wait_endpoint() {
        let (svc, _, _d) = agent_setup(&[("AGENT_API", "true")]);
        let (status, _, body) = send(
            &svc,
            "POST",
            "/api/wait",
            &[JSON],
            r#"{"until":"change","since":"now","timeout_ms":200}"#,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let v = as_json(&body);
        assert_eq!(v["data"]["timed_out"], true);
        assert_eq!(v["data"]["changed"], false);
        assert_eq!(v["data"]["screen_width"], 1920);
        assert!(v["data"].get("image").is_none());

        let (status, _, body) = send(
            &svc,
            "POST",
            "/api/wait",
            &[JSON],
            r#"{"until":"idle","idle_ms":100,"timeout_ms":1000,"screenshot":true,"max_width":480}"#,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let v = as_json(&body);
        assert_eq!(v["data"]["timed_out"], false);
        assert_eq!(
            (v["data"]["width"].as_u64(), v["data"]["height"].as_u64()),
            (Some(480), Some(270))
        );

        for bad in [
            r#"{"until":"never"}"#,
            r#"{"until":"idle","idle_ms":5000,"timeout_ms":1000}"#,
            r#"{"until":"change","region":{"x":5000,"y":0,"width":10,"height":10}}"#,
            "{oops",
        ] {
            let (status, _, _) = send(&svc, "POST", "/api/wait", &[JSON], bad).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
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

    /// Poll `/api/actions` until a settled frame is listed.
    async fn settled_actions(svc: &axum::routing::RouterIntoService<Body>) -> serde_json::Value {
        for _ in 0..100 {
            let (_, _, body) = send(svc, "GET", "/api/actions", &[], "").await;
            let v = as_json(&body);
            let records = v["data"]["records"].as_array().unwrap();
            if records.iter().any(|r| r["kind"] == "settled") {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("no settled frame");
    }

    #[tokio::test]
    async fn actions_are_recorded_around_input() {
        let (svc, _, _d) = agent_setup(&[("RECORD_AFTER_MS", "0")]);
        let input = r#"{"note":"open it","actions":[{"type":"click","x":5,"y":6},{"type":"type","text":"secret"}]}"#;
        assert_eq!(
            send(&svc, "POST", "/api/input", &[JSON], input).await.0,
            StatusCode::OK
        );
        let v = settled_actions(&svc).await;
        assert_eq!(v["data"]["mode"], "agent");
        let records = v["data"]["records"].as_array().unwrap();
        assert_eq!(records.len(), 2, "{records:?}");
        let (before, settled) = (&records[0], &records[1]);
        assert_eq!(before["kind"], "before");
        assert_eq!(before["inputs"], json!([]));
        assert_eq!(
            (before["width"].as_u64(), before["height"].as_u64()),
            (Some(1280), Some(720))
        );
        assert_eq!(settled["kind"], "settled");
        assert_eq!(settled["still"], false, "no quiet second yet");
        let inputs = &settled["inputs"];
        assert_eq!(inputs[0]["who"], "agent");
        assert_eq!(inputs[0]["note"], "open it");
        assert_eq!(inputs[0]["action"], "click");
        assert_eq!(inputs[1]["chars"], 6);
        assert!(!v.to_string().contains("secret"));

        let seq = before["seq"].as_u64().unwrap();
        let (status, h, jpg) = send(&svc, "GET", &format!("/api/actions/{seq}.jpg"), &[], "").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(h[header::CONTENT_TYPE], "image/jpeg");
        assert_eq!(&jpg[..2], &[0xff, 0xd8]);
        for bad in [
            "/api/actions/999.jpg",
            "/api/actions/x.jpg",
            "/api/actions/1.png",
        ] {
            assert_eq!(
                send(&svc, "GET", bad, &[], "").await.0,
                StatusCode::NOT_FOUND,
                "{bad}"
            );
        }
        let last = settled["seq"].as_u64().unwrap();
        let (_, _, body) = send(&svc, "GET", &format!("/api/actions?since={last}"), &[], "").await;
        assert_eq!(as_json(&body)["data"]["records"], json!([]));
        let (_, _, body) = send(&svc, "GET", &format!("/api/actions?since={seq}"), &[], "").await;
        assert_eq!(as_json(&body)["data"]["records"][0]["seq"], last);
    }

    #[tokio::test]
    async fn mcp_notes_are_recorded() {
        let (svc, agent, _d) = agent_setup(&[("RECORD_AFTER_MS", "0"), ("RECORD_TEXT", "1")]);
        let call = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"type","arguments":{"text":"hi","note":"greet"}}}"#;
        let (_, _, body) = send(&svc, "POST", "/api/mcp", &[JSON], call).await;
        assert_eq!(as_json(&body)["result"]["content"][0]["text"], "done");
        assert_eq!(agent.steps.lock().unwrap().len(), 1);
        let v = settled_actions(&svc).await;
        let settled = &v["data"]["records"][1];
        assert_eq!(settled["inputs"][0]["note"], "greet");
        assert_eq!(settled["inputs"][0]["text"], "hi");
        let list = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#;
        let (_, _, body) = send(&svc, "POST", "/api/mcp", &[JSON], list).await;
        for t in as_json(&body)["result"]["tools"].as_array().unwrap() {
            assert_eq!(
                t["inputSchema"]["properties"]["note"]["type"], "string",
                "{}",
                t["name"]
            );
        }
    }

    #[tokio::test]
    async fn mcp_clipboard_set_is_recorded() {
        let (svc, _, _d) = agent_setup(&[("RECORD_AFTER_MS", "0")]);
        let call = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"clipboard_set","arguments":{"text":"hunter2","note":"paste the token"}}}"#;
        let (_, _, body) = send(&svc, "POST", "/api/mcp", &[JSON], call).await;
        assert_eq!(as_json(&body)["result"]["content"][0]["text"], "done");
        let v = settled_actions(&svc).await;
        let input = &v["data"]["records"][1]["inputs"][0];
        assert_eq!(input["action"], "clipboard_set");
        assert_eq!(input["chars"], 7);
        assert_eq!(input["who"], "agent");
        assert_eq!(input["note"], "paste the token");
        assert!(!v.to_string().contains("hunter2"));
    }

    #[tokio::test]
    async fn record_switch() {
        let (svc, _, _d) = agent_setup(&[("RECORD_AFTER_MS", "60000")]);
        let get_mode = |svc| async move {
            as_json(&send(svc, "GET", "/api/record", &[], "").await.2)["data"]["mode"].clone()
        };
        let state = |svc| async move {
            as_json(&send(svc, "GET", "/api/state?id=-1", &[], "").await.2)["data"].clone()
        };
        let actions = |svc| async move {
            as_json(&send(svc, "GET", "/api/actions", &[], "").await.2)["data"].clone()
        };
        assert_eq!(get_mode(&svc).await, "agent");
        let s0 = state(&svc).await;
        assert_eq!(s0["config"]["recordMode"], "agent");

        let click = r#"{"actions":[{"type":"click","x":5,"y":6}]}"#;
        assert_eq!(
            send(&svc, "POST", "/api/input", &[JSON], click).await.0,
            StatusCode::OK
        );
        assert_eq!(actions(&svc).await["recording"], true);

        // Refusals change nothing.
        let off = r#"{"mode":"off"}"#;
        let cross = ("sec-fetch-site", "cross-site");
        assert_eq!(
            send(&svc, "PUT", "/api/record", &[JSON, cross], off)
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            send(&svc, "PUT", "/api/record", &[], off).await.0,
            StatusCode::UNSUPPORTED_MEDIA_TYPE
        );
        let bad = r#"{"mode":"sometimes"}"#;
        assert_eq!(
            send(&svc, "PUT", "/api/record", &[JSON], bad).await.0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(get_mode(&svc).await, "agent");

        // Off during a window closes it and keeps its inputs.
        let (status, _, body) = send(&svc, "PUT", "/api/record", &[JSON], off).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(as_json(&body)["data"]["mode"], "off");
        let a = actions(&svc).await;
        assert_eq!(
            (a["mode"].clone(), a["recording"].clone()),
            (json!("off"), json!(false))
        );
        let records = a["records"].as_array().unwrap().clone();
        let last = records.last().unwrap();
        assert_eq!(last["kind"], "settled");
        assert_eq!(last["inputs"][0]["action"], "click");
        let s1 = state(&svc).await;
        assert!(s1["id"].as_i64() > s0["id"].as_i64(), "the state changed");
        assert_eq!(s1["config"]["recordMode"], "off");
        assert_eq!(
            send(&svc, "POST", "/api/input", &[JSON], click).await.0,
            StatusCode::OK
        );
        assert_eq!(
            actions(&svc).await["records"].as_array().unwrap().len(),
            records.len()
        );

        // And on again.
        let all = r#"{"mode":"all"}"#;
        assert_eq!(
            send(&svc, "PUT", "/api/record", &[JSON], all).await.0,
            StatusCode::OK
        );
        assert_eq!(
            send(&svc, "POST", "/api/input", &[JSON], click).await.0,
            StatusCode::OK
        );
        let a = actions(&svc).await;
        assert_eq!(a["recording"], true);
        assert!(a["records"].as_array().unwrap().len() > records.len());

        // No MCP tool switches recording.
        let list = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
        let tools = send(&svc, "POST", "/api/mcp", &[JSON], list).await.2;
        assert!(!String::from_utf8_lossy(&tools).contains("record"));
    }

    #[tokio::test]
    async fn actions_off_and_behind_the_password() {
        let (svc, agent, _d) = agent_setup(&[("RECORD", "off")]);
        let input = r#"{"actions":[{"type":"click","x":5,"y":6}]}"#;
        assert_eq!(
            send(&svc, "POST", "/api/input", &[JSON], input).await.0,
            StatusCode::OK
        );
        assert!(!agent.steps.lock().unwrap().is_empty());
        let (_, _, body) = send(&svc, "GET", "/api/actions", &[], "").await;
        let v = as_json(&body);
        assert_eq!(v["data"]["mode"], "off");
        assert_eq!(v["data"]["records"], json!([]));

        let (svc, _, _d) = agent_setup(&[("WEB_PASSWORD", "pw")]);
        for p in ["/api/actions", "/api/actions/1.jpg", "/api/record"] {
            assert_eq!(
                send(&svc, "GET", p, &[], "").await.0,
                StatusCode::UNAUTHORIZED,
                "{p}"
            );
        }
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
            ("WEB_PASSWORD", "pw"),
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
        // Served with the agent API off, behind the password and URL root.
        let (svc, agent, _d) = agent_setup(&[
            ("AGENT_API", "false"),
            ("WEB_PASSWORD", "pw"),
            ("RELATIVE_URL_ROOT", "approot"),
        ]);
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
                "list_windows",
                "wait",
                "exec",
                "read_file",
                "write_file",
                "clipboard_get",
                "clipboard_set"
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

        let (_, _, body) = call(json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call",
            "params": {"name": "wait", "arguments": {"until": "change", "since": "now", "timeout_ms": 200}}}))
        .await;
        let v = as_json(&body);
        assert_eq!(v["result"]["structuredContent"]["timed_out"], true);
        assert_eq!(v["result"]["content"].as_array().unwrap().len(), 1);

        let (_, _, body) = call(json!({"jsonrpc": "2.0", "id": 10, "method": "tools/call",
            "params": {"name": "wait", "arguments": {"until": "idle", "idle_ms": 100, "timeout_ms": 1000, "screenshot": true, "max_width": 960}}}))
        .await;
        let v = as_json(&body);
        assert_eq!(v["result"]["structuredContent"]["timed_out"], false);
        assert_eq!(v["result"]["content"][1]["type"], "image");

        let (_, _, body) = call(json!({"jsonrpc": "2.0", "id": 11, "method": "tools/call",
            "params": {"name": "wait", "arguments": {"until": "later"}}}))
        .await;
        assert_eq!(as_json(&body)["result"]["isError"], true);

        let (status, _, body) = send(&svc, "POST", "/api/mcp", &[JSON], "{oops").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(as_json(&body)["error"]["code"], -32700);

        assert_eq!(
            send(&svc, "GET", "/api/mcp", &[], "").await.0,
            StatusCode::METHOD_NOT_ALLOWED
        );
    }

    async fn state_data(svc: &axum::routing::RouterIntoService<Body>) -> serde_json::Value {
        let (_, _, body) = send(svc, "GET", "/api/state?id=-1", &[], "").await;
        as_json(&body)["data"].clone()
    }

    async fn mcp_call(
        svc: &axum::routing::RouterIntoService<Body>,
        name: &str,
        args: serde_json::Value,
    ) -> serde_json::Value {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": name, "arguments": args}});
        let (_, _, b) = send(svc, "POST", "/api/mcp", &[JSON], &body.to_string()).await;
        as_json(&b)["result"].clone()
    }

    #[tokio::test]
    async fn agent_pause() {
        let (svc, agent, _d) = agent_setup(&[("AGENT_API", "true")]);
        let steps = || agent.steps.lock().unwrap().len();
        let s = state_data(&svc).await;
        assert_eq!(s["agentPaused"], false);
        assert!(s["agentAction"].is_null());

        let click = r#"{"actions":[{"type":"click","x":512,"y":300}]}"#;
        assert_eq!(
            send(&svc, "POST", "/api/input", &[JSON], click).await.0,
            StatusCode::OK
        );
        let a = state_data(&svc).await["agentAction"].clone();
        assert_eq!((a["x"].clone(), a["y"].clone()), (json!(512), json!(300)));
        assert_eq!(a["click"], true);
        assert_eq!(a["text"], "Clicked at 512, 300");
        assert!(a["agoMs"].as_u64().unwrap() < 5000);
        let seq = a["seq"].as_u64().unwrap();

        // An agent's typed text is counted, never shown.
        let (status, _, _) =
            send(&svc, "POST", "/api/type", &[JSON], r#"{"text":"hunter2"}"#).await;
        assert_eq!(status, StatusCode::OK);
        let a = state_data(&svc).await["agentAction"].clone();
        assert_eq!(a["text"], "Typed 7 characters");
        assert_eq!(a["x"], 512, "the pointer stays where it was");
        assert_eq!(a["click"], false);
        assert!(a["seq"].as_u64().unwrap() > seq);

        // The page's own typing is not an agent action.
        let page = ("x-vncd-client", "page");
        send(&svc, "POST", "/api/type", &[JSON, page], r#"{"text":"a"}"#).await;
        assert_eq!(
            state_data(&svc).await["agentAction"]["text"],
            "Typed 7 characters"
        );

        let (status, _, b) = send(
            &svc,
            "POST",
            "/api/agent/pause",
            &[JSON],
            r#"{"paused":true}"#,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(as_json(&b)["data"]["agentPaused"], true);
        assert_eq!(state_data(&svc).await["agentPaused"], true);

        let before = steps();
        let (status, _, b) = send(&svc, "POST", "/api/input", &[JSON], click).await;
        assert_eq!(status, StatusCode::LOCKED);
        assert_eq!(as_json(&b)["code"], 423);
        assert_eq!(as_json(&b)["errorMessage"], "Paused by the user");
        let (status, _, _) = send(&svc, "POST", "/api/type", &[JSON], r#"{"text":"a"}"#).await;
        assert_eq!(status, StatusCode::LOCKED);
        let r = mcp_call(&svc, "click", json!({"x": 1, "y": 2})).await;
        assert_eq!(r["isError"], true);
        assert!(
            r["content"][0]["text"]
                .as_str()
                .unwrap()
                .starts_with("Paused by the user")
        );
        assert_eq!(steps(), before, "nothing ran while paused");

        // Looking and the person's own typing still work.
        let (status, _, _) = send(&svc, "GET", "/api/screenshot", &[], "").await;
        assert_eq!(status, StatusCode::OK);
        let (status, _, _) = send(&svc, "GET", "/api/windows", &[], "").await;
        assert_eq!(status, StatusCode::OK);
        let r = mcp_call(&svc, "screenshot", json!({"max_width": 64})).await;
        assert_eq!(r["content"][0]["type"], "image");
        let r = mcp_call(&svc, "list_windows", json!({})).await;
        assert_eq!(r["structuredContent"]["active"], 7);
        let (status, _, _) =
            send(&svc, "POST", "/api/type", &[JSON, page], r#"{"text":"a"}"#).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(steps(), before + 1);

        send(
            &svc,
            "POST",
            "/api/agent/pause",
            &[JSON],
            r#"{"paused":false}"#,
        )
        .await;
        assert_eq!(state_data(&svc).await["agentPaused"], false);
        assert_eq!(
            send(&svc, "POST", "/api/input", &[JSON], click).await.0,
            StatusCode::OK
        );
        let r = mcp_call(&svc, "key", json!({"keys": "ctrl+l"})).await;
        assert_eq!(r["content"][0]["text"], "done");
        assert_eq!(
            state_data(&svc).await["agentAction"]["text"],
            "Pressed ctrl+l"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn agent_pause_covers_exec_files_and_clipboard() {
        crate::procs::become_subreaper();
        crate::procs::start_reaper().unwrap();
        // The desktop user's home is a temporary directory, so the test
        // needs no access to /root and runs without root.
        let home = tempfile::tempdir().unwrap();
        let (state, fake, _d) = setup(&[("AGENT_API", "true")]);
        let mut cfg = state.cfg.clone();
        cfg.home = home.path().to_path_buf();
        let state = AppState::with_agent(cfg, fake, Arc::new(FakeAgent::default()));
        let auth = web_auth(&state.cfg);
        let svc = app(state, auth);
        let marker = home.path().join("ran");
        let touch = json!({"command": format!("touch {}", marker.display())});
        let pause = |on: bool| {
            let svc = svc.clone();
            async move {
                let body = format!(r#"{{"paused":{on}}}"#);
                send(&svc, "POST", "/api/agent/pause", &[JSON], &body)
                    .await
                    .0
            }
        };
        let text = |r: &serde_json::Value| r["content"][0]["text"].as_str().unwrap().to_string();

        mcp_call(&svc, "clipboard_set", json!({"text": "before"})).await;
        assert_eq!(pause(true).await, StatusCode::OK);
        for (name, args) in [
            ("exec", touch.clone()),
            (
                "write_file",
                json!({"path": "vncd-paused-test", "content": "x"}),
            ),
            ("clipboard_set", json!({"text": "while paused"})),
        ] {
            let r = mcp_call(&svc, name, args).await;
            assert_eq!(r["isError"], true, "{name}");
            assert!(text(&r).starts_with("Paused by the user"), "{name}");
        }
        assert!(!marker.exists(), "exec ran while paused");
        // Reads keep working.
        let r = mcp_call(&svc, "clipboard_get", json!({})).await;
        assert_eq!(text(&r), "before");
        assert!(!home.path().join("vncd-paused-test").exists());
        std::fs::write(home.path().join("seen.txt"), "here").unwrap();
        let r = mcp_call(&svc, "read_file", json!({"path": "seen.txt"})).await;
        assert_eq!(text(&r), "here");

        assert_eq!(pause(false).await, StatusCode::OK);
        let r = mcp_call(&svc, "exec", touch).await;
        assert_eq!(r["structuredContent"]["exit_code"], 0, "{r}");
        assert!(marker.exists());
    }

    #[tokio::test]
    async fn agent_pause_api_guard() {
        // Served with the agent API off: agents can still reach /api/type.
        let (svc, _, _d) = agent_setup(&[
            ("AGENT_API", "false"),
            ("WEB_PASSWORD", "pw"),
            ("RELATIVE_URL_ROOT", "approot"),
        ]);
        let enc = base64::engine::general_purpose::STANDARD.encode("root:pw");
        let auth = format!("Basic {enc}");
        let auth = ("authorization", auth.as_str());
        let url = "/approot/api/agent/pause";
        let on = r#"{"paused":true}"#;
        assert_eq!(
            send(&svc, "POST", url, &[JSON], on).await.0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            send(
                &svc,
                "POST",
                url,
                &[JSON, auth, ("sec-fetch-site", "cross-site")],
                on
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            send(
                &svc,
                "POST",
                url,
                &[auth, ("content-type", "text/plain")],
                on
            )
            .await
            .0,
            StatusCode::UNSUPPORTED_MEDIA_TYPE
        );
        for bad in ["{}", r#"{"paused":"yes"}"#, "nope"] {
            assert_eq!(
                send(&svc, "POST", url, &[JSON, auth], bad).await.0,
                StatusCode::BAD_REQUEST,
                "{bad}"
            );
        }
        assert_eq!(
            send(&svc, "POST", url, &[JSON, auth], on).await.0,
            StatusCode::OK
        );
        assert_eq!(
            send(
                &svc,
                "POST",
                "/approot/api/type",
                &[JSON, auth],
                r#"{"text":"a"}"#
            )
            .await
            .0,
            StatusCode::LOCKED
        );
    }

    #[tokio::test]
    async fn agent_action_ends_long_poll() {
        let (svc, _, _d) = agent_setup(&[("AGENT_API", "true")]);
        let id = state_data(&svc).await["id"].as_i64().unwrap();
        let poll = {
            let svc = svc.clone();
            tokio::spawn(async move {
                let uri = format!("/api/state?id={id}");
                as_json(&send(&svc, "GET", &uri, &[], "").await.2)["data"].clone()
            })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        let click = r#"{"actions":[{"type":"move","x":3,"y":4}]}"#;
        send(&svc, "POST", "/api/input", &[JSON], click).await;
        let s = tokio::time::timeout(Duration::from_secs(5), poll)
            .await
            .expect("the long poll ended")
            .unwrap();
        assert_eq!(s["agentAction"]["text"], "Moved to 3, 4");

        let id = s["id"].as_i64().unwrap();
        let poll = {
            let svc = svc.clone();
            tokio::spawn(async move {
                let uri = format!("/api/state?id={id}");
                as_json(&send(&svc, "GET", &uri, &[], "").await.2)["data"].clone()
            })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        send(
            &svc,
            "POST",
            "/api/agent/pause",
            &[JSON],
            r#"{"paused":true}"#,
        )
        .await;
        let s = tokio::time::timeout(Duration::from_secs(5), poll)
            .await
            .expect("the long poll ended")
            .unwrap();
        assert_eq!(s["agentPaused"], true);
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
        let (state, home, _d) = upload_setup(&[("WEB_PASSWORD", "pw")]);
        let public = app(state.clone(), web_auth(&state.cfg));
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
