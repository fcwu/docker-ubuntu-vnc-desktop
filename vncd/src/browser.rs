//! The Browser API: `/api/browser/...` forwards to Chromium's DevTools
//! endpoint on 127.0.0.1, starting Chromium when nothing listens there.
//!
//! Requests are written by hand over TCP: the DevTools server answers small
//! JSON documents, and WebSocket upgrades are spliced through unchanged.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use hyper_util::rt::TokioIo;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tracing::{info, warn};

use crate::auth::SessionEnd;
use crate::config::Config;
use crate::procs;
use crate::programs::{self, ProgramSpec};
use crate::supervisor::build_command;

/// Chromium's DevTools port inside the container, set by
/// `/etc/chromium.d/vncd-remote-debugging`.
pub const CDP_PORT: u16 = 9222;
pub const PREFIX: &str = "/api/browser";
const START_TIMEOUT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(200);
const IO_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_BODY: usize = 1 << 20;
const MAX_ANSWER: usize = 16 << 20;
/// Headers of a WebSocket upgrade that go to Chromium and back.
const WS_HEADERS: [HeaderName; 5] = [
    header::SEC_WEBSOCKET_KEY,
    header::SEC_WEBSOCKET_VERSION,
    header::SEC_WEBSOCKET_EXTENSIONS,
    header::SEC_WEBSOCKET_PROTOCOL,
    header::SEC_WEBSOCKET_ACCEPT,
];

pub struct Browser {
    port: u16,
    /// How to start Chromium; `None` never starts anything.
    launch: Option<ProgramSpec>,
    start_timeout: Duration,
    starting: tokio::sync::Mutex<()>,
}

impl Browser {
    pub fn new(cfg: &Config) -> Arc<Self> {
        Self::with(CDP_PORT, Some(programs::browser(cfg)), START_TIMEOUT)
    }

    pub fn with(port: u16, launch: Option<ProgramSpec>, start_timeout: Duration) -> Arc<Self> {
        Arc::new(Self {
            port,
            launch,
            start_timeout,
            starting: tokio::sync::Mutex::new(()),
        })
    }

    async fn connect(&self) -> std::io::Result<TcpStream> {
        TcpStream::connect(("127.0.0.1", self.port)).await
    }

    /// A connection to the DevTools port, starting Chromium first if
    /// nothing listens there.
    async fn reach(&self) -> Result<TcpStream, String> {
        if let Ok(s) = self.connect().await {
            return Ok(s);
        }
        let _one = self.starting.lock().await;
        if let Ok(s) = self.connect().await {
            return Ok(s);
        }
        let failed = "Chromium did not open its DevTools port; close Chromium and try again";
        let Some(spec) = &self.launch else {
            return Err(failed.into());
        };
        info!("browser api: starting Chromium");
        let started = build_command(spec).and_then(|(mut cmd, ident)| {
            cmd.stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            Ok(procs::spawn(&mut cmd, ident.as_ref())?)
        });
        if let Err(e) = started {
            warn!("browser api: cannot start Chromium: {e:#}");
            return Err(format!("cannot start Chromium: {e:#}"));
        }
        let deadline = tokio::time::Instant::now() + self.start_timeout;
        loop {
            tokio::time::sleep(POLL).await;
            if let Ok(s) = self.connect().await {
                return Ok(s);
            }
            if tokio::time::Instant::now() >= deadline {
                warn!("browser api: {failed}");
                return Err(failed.into());
            }
        }
    }
}

/// Time Chromium gets to write its profile and quit when the container stops.
pub const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

/// Ask the Chromium on `port` to quit with the DevTools `Browser.close`
/// command and wait until it is gone. A Chromium still running when `vncd`
/// exits is killed with SIGKILL and loses the cookies it has not written
/// yet; `Browser.close` makes it write them first. Returns whether a
/// Chromium answered and quit in time.
pub async fn close(port: u16, timeout: Duration) -> bool {
    match tokio::time::timeout(timeout, close_and_wait(port)).await {
        Ok(Ok(closed)) => closed,
        Ok(Err(e)) => {
            warn!("cannot close Chromium: {e}");
            false
        }
        Err(_) => {
            warn!("Chromium did not quit within {timeout:?}");
            false
        }
    }
}

async fn close_and_wait(port: u16) -> std::io::Result<bool> {
    let bad = |m: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, m.to_string());
    let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)).await else {
        return Ok(false);
    };
    s.write_all(&request_head("GET", "/json/version", port, &[]))
        .await?;
    // Chromium keeps the connection open, so read only what it announced.
    let head = read_head(&mut s).await?;
    let len: usize = head
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| bad("no Content-Length"))?;
    let mut body = head.rest;
    while body.len() < len {
        let mut chunk = [0u8; 4096];
        let n = s.read(&mut chunk).await?;
        if n == 0 {
            return Err(bad("connection closed before the body"));
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(len);
    let v: Value = serde_json::from_slice(&body).map_err(|_| bad("bad /json/version"))?;
    let path = v["webSocketDebuggerUrl"]
        .as_str()
        .and_then(|u| u.strip_prefix("ws://"))
        .and_then(|r| r.find('/').map(|i| r[i..].to_string()))
        .ok_or_else(|| bad("no webSocketDebuggerUrl"))?;

    let mut s = TcpStream::connect(("127.0.0.1", port)).await?;
    let upgrade = [
        ("Upgrade", "websocket"),
        ("Connection", "Upgrade"),
        ("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="),
        ("Sec-WebSocket-Version", "13"),
    ]
    .map(|(k, v)| (k.to_string(), v.to_string()));
    s.write_all(&request_head("GET", &path, port, &upgrade))
        .await?;
    if read_head(&mut s).await?.status != StatusCode::SWITCHING_PROTOCOLS {
        return Err(bad("DevTools refused the WebSocket"));
    }
    s.write_all(&client_text_frame(br#"{"id":1,"method":"Browser.close"}"#))
        .await?;
    // The DevTools port closes early in Chromium's shutdown; the profile is
    // written after that, so wait for the process too.
    while TcpStream::connect(("127.0.0.1", port)).await.is_ok() || chromium_running() {
        tokio::time::sleep(POLL).await;
    }
    Ok(true)
}

/// One masked text frame, as a WebSocket client sends it. `payload` is
/// shorter than 126 bytes.
fn client_text_frame(payload: &[u8]) -> Vec<u8> {
    assert!(payload.len() < 126);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0x5a5a_5a5a);
    let mask = nanos.to_le_bytes();
    let mut f = vec![0x81, 0x80 | payload.len() as u8];
    f.extend_from_slice(&mask);
    f.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    f
}

/// Whether a Chromium browser process (not one of its helpers) runs.
fn chromium_running() -> bool {
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return false;
    };
    dir.flatten().any(|e| {
        std::fs::read(e.path().join("cmdline")).is_ok_and(|c| {
            let mut args = c.split(|b| *b == 0);
            args.next().is_some_and(|a| a.ends_with(b"/chromium"))
                && !args.any(|a| a.starts_with(b"--type="))
        })
    })
}

/// Where clients reach the DevTools WebSockets: the host they asked, under
/// the URL root, with `wss` behind a TLS proxy. Without a trailing slash.
fn public_base(headers: &HeaderMap, root: Option<&str>) -> (&'static str, String) {
    let tls = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("https"));
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("localhost");
    let root = root.map(|r| format!("/{r}")).unwrap_or_default();
    (
        if tls { "wss" } else { "ws" },
        format!("{host}{root}{PREFIX}"),
    )
}

/// Point Chromium's own WebSocket URLs at the proxy: `ws://127.0.0.1:P/x`
/// becomes `ws://HOST/ROOT/api/browser/x`, and the `ws=127.0.0.1:P/x`
/// parameter of `devtoolsFrontendUrl` likewise.
pub fn rewrite_json(body: &[u8], port: u16, scheme: &str, base: &str) -> Option<Vec<u8>> {
    let mut v: Value = serde_json::from_slice(body).ok()?;
    let local = format!("ws://127.0.0.1:{port}/");
    let param = format!("ws=127.0.0.1:{port}/");
    fn walk(v: &mut Value, f: &dyn Fn(&str) -> Option<String>) {
        match v {
            Value::String(s) => {
                if let Some(n) = f(s) {
                    *s = n;
                }
            }
            Value::Array(a) => a.iter_mut().for_each(|x| walk(x, f)),
            Value::Object(o) => o.values_mut().for_each(|x| walk(x, f)),
            _ => {}
        }
    }
    walk(&mut v, &|s| {
        if let Some(rest) = s.strip_prefix(&local) {
            return Some(format!("{scheme}://{base}/{rest}"));
        }
        s.contains(&param)
            .then(|| s.replace(&param, &format!("{scheme}={base}/")))
    });
    serde_json::to_vec(&v).ok()
}

/// The status line and headers of an HTTP/1.1 answer, and the bytes read
/// past them.
struct Head {
    status: StatusCode,
    headers: Vec<(String, String)>,
    rest: Vec<u8>,
}

impl Head {
    fn get(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

async fn read_head(s: &mut TcpStream) -> std::io::Result<Head> {
    let bad = |m: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, m.to_string());
    let mut buf = Vec::new();
    let end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if buf.len() > 64 * 1024 {
            return Err(bad("answer head too long"));
        }
        let mut chunk = [0u8; 4096];
        let n = s.read(&mut chunk).await?;
        if n == 0 {
            return Err(bad("connection closed before the answer"));
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let text = String::from_utf8_lossy(&buf[..end]).into_owned();
    let mut lines = text.split("\r\n");
    let status = lines
        .next()
        .and_then(|l| l.split(' ').nth(1))
        .and_then(|c| c.parse::<u16>().ok())
        .and_then(|c| StatusCode::from_u16(c).ok())
        .ok_or_else(|| bad("bad status line"))?;
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    Ok(Head {
        status,
        headers,
        rest: buf[end + 4..].to_vec(),
    })
}

/// The request head sent to Chromium: its own `Host`, and nothing of the
/// client's credentials or origin.
fn request_head(method: &str, target: &str, port: u16, extra: &[(String, String)]) -> Vec<u8> {
    let mut h = format!("{method} {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n");
    for (k, v) in extra {
        h.push_str(&format!("{k}: {v}\r\n"));
    }
    h.push_str("\r\n");
    h.into_bytes()
}

fn is_upgrade(headers: &HeaderMap) -> bool {
    headers
        .get(header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
}

fn error(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, msg.into()).into_response()
}

/// Serve one `/api/browser/...` request.
/// Called when a WebSocket client is spliced to Chromium; what it returns
/// is dropped when the connection ends.
pub type OnOpen = Box<dyn FnOnce() -> Box<dyn Send> + Send>;

pub async fn proxy(
    browser: &Browser,
    cfg: &Config,
    mut req: Request,
    end: SessionEnd,
    on_open: Option<OnOpen>,
) -> Response {
    let path = req.uri().path();
    let rest = path.strip_prefix(PREFIX).unwrap_or(path);
    let rest = if rest.is_empty() { "/" } else { rest };
    // The web password may come as `token`; it never goes to Chromium.
    let query = req.uri().query().map(|q| {
        q.split('&')
            .filter(|kv| *kv != "token" && !kv.starts_with("token="))
            .collect::<Vec<_>>()
            .join("&")
    });
    let target = match query.filter(|q| !q.is_empty()) {
        Some(q) => format!("{rest}?{q}"),
        None => rest.to_string(),
    };
    let mut tcp = match browser.reach().await {
        Ok(s) => s,
        Err(e) => return error(StatusCode::SERVICE_UNAVAILABLE, e),
    };
    if is_upgrade(req.headers()) {
        let mut extra = vec![
            ("Upgrade".to_string(), "websocket".to_string()),
            ("Connection".to_string(), "Upgrade".to_string()),
        ];
        for name in &WS_HEADERS {
            if let Some(v) = req.headers().get(name).and_then(|v| v.to_str().ok()) {
                extra.push((name.to_string(), v.to_string()));
            }
        }
        let on_upgrade = hyper::upgrade::on(&mut req);
        return websocket(tcp, browser.port, &target, &extra, on_upgrade, end, on_open).await;
    }
    let (base_scheme, base) = public_base(req.headers(), cfg.relative_url_root.as_deref());
    let method = req.method().to_string();
    let content_type = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let body = match axum::body::to_bytes(req.into_body(), MAX_BODY).await {
        Ok(b) => b,
        Err(_) => return error(StatusCode::PAYLOAD_TOO_LARGE, "request body too large"),
    };
    let mut extra = vec![
        ("Connection".to_string(), "close".to_string()),
        ("Content-Length".to_string(), body.len().to_string()),
    ];
    if let Some(ct) = content_type {
        extra.push(("Content-Type".to_string(), ct));
    }
    let answer = tokio::time::timeout(IO_TIMEOUT, async {
        tcp.write_all(&request_head(&method, &target, browser.port, &extra))
            .await?;
        tcp.write_all(&body).await?;
        let head = read_head(&mut tcp).await?;
        let mut body = head.rest.clone();
        let want = head
            .get("content-length")
            .and_then(|v| v.parse::<usize>().ok());
        let mut chunk = [0u8; 8192];
        while want.is_none_or(|w| body.len() < w) && body.len() < MAX_ANSWER {
            let n = tcp.read(&mut chunk).await?;
            if n == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..n]);
        }
        if let Some(w) = want {
            body.truncate(w);
        }
        std::io::Result::Ok((head, body))
    })
    .await;
    let (head, body) = match answer {
        Ok(Ok(a)) => a,
        Ok(Err(e)) => return error(StatusCode::BAD_GATEWAY, format!("Chromium: {e}")),
        Err(_) => return error(StatusCode::GATEWAY_TIMEOUT, "Chromium did not answer"),
    };
    let ct = head.get("content-type").map(str::to_string);
    let body = match ct.as_deref() {
        Some(t) if t.starts_with("application/json") => {
            rewrite_json(&body, browser.port, base_scheme, &base).unwrap_or(body)
        }
        _ => body,
    };
    let mut res = Response::new(Body::from(body));
    *res.status_mut() = head.status;
    if let Some(t) = ct.and_then(|t| HeaderValue::from_str(&t).ok()) {
        res.headers_mut().insert(header::CONTENT_TYPE, t);
    }
    res
}

/// Ask Chromium to upgrade, answer the client with Chromium's answer, and
/// splice the two connections until either side or the session ends.
async fn websocket(
    mut tcp: TcpStream,
    port: u16,
    target: &str,
    extra: &[(String, String)],
    on_upgrade: hyper::upgrade::OnUpgrade,
    end: SessionEnd,
    on_open: Option<OnOpen>,
) -> Response {
    let head = tokio::time::timeout(IO_TIMEOUT, async {
        tcp.write_all(&request_head("GET", target, port, extra))
            .await?;
        read_head(&mut tcp).await
    })
    .await;
    let head = match head {
        Ok(Ok(h)) => h,
        Ok(Err(e)) => return error(StatusCode::BAD_GATEWAY, format!("Chromium: {e}")),
        Err(_) => return error(StatusCode::GATEWAY_TIMEOUT, "Chromium did not answer"),
    };
    if head.status != StatusCode::SWITCHING_PROTOCOLS {
        return error(
            head.status,
            String::from_utf8_lossy(&head.rest).into_owned(),
        );
    }
    let mut res = Response::new(Body::empty());
    *res.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
    let h = res.headers_mut();
    h.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
    h.insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
    for name in &WS_HEADERS {
        if let Some(v) = head
            .get(name.as_str())
            .and_then(|v| HeaderValue::from_str(v).ok())
        {
            h.insert(name.clone(), v);
        }
    }
    let early = head.rest;
    tokio::spawn(async move {
        let client = match on_upgrade.await {
            Ok(u) => u,
            Err(e) => {
                warn!("browser api: upgrade failed: {e}");
                return;
            }
        };
        let _open = on_open.map(|f| f());
        let mut client = TokioIo::new(client);
        if !early.is_empty() && client.write_all(&early).await.is_err() {
            return;
        }
        tokio::select! {
            _ = tokio::io::copy_bidirectional(&mut client, &mut tcp) => {}
            _ = end.wait() => {}
        }
    });
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_websocket_urls() {
        let body = br#"[{"id":"A","webSocketDebuggerUrl":"ws://127.0.0.1:9222/devtools/page/A",
            "devtoolsFrontendUrl":"/devtools/inspector.html?ws=127.0.0.1:9222/devtools/page/A",
            "url":"https://example.com/ws://127.0.0.1:9222/"}]"#;
        let out = rewrite_json(body, 9222, "wss", "example.com/desk/api/browser").unwrap();
        let v: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(
            v[0]["webSocketDebuggerUrl"],
            "wss://example.com/desk/api/browser/devtools/page/A"
        );
        assert_eq!(
            v[0]["devtoolsFrontendUrl"],
            "/devtools/inspector.html?wss=example.com/desk/api/browser/devtools/page/A"
        );
        // Only URLs that start with the DevTools address change.
        assert_eq!(v[0]["url"], "https://example.com/ws://127.0.0.1:9222/");
        assert!(rewrite_json(b"not json", 9222, "ws", "x").is_none());
    }

    #[test]
    fn public_base_follows_the_request() {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, HeaderValue::from_static("localhost:6080"));
        assert_eq!(
            public_base(&h, None),
            ("ws", "localhost:6080/api/browser".to_string())
        );
        h.insert("x-forwarded-proto", HeaderValue::from_static("https"));
        assert_eq!(
            public_base(&h, Some("desk")),
            ("wss", "localhost:6080/desk/api/browser".to_string())
        );
    }

    #[test]
    fn request_head_has_only_the_given_headers() {
        let h = request_head(
            "PUT",
            "/json/new?about:blank",
            9222,
            &[("Content-Length".into(), "0".into())],
        );
        assert_eq!(
            String::from_utf8(h).unwrap(),
            "PUT /json/new?about:blank HTTP/1.1\r\nHost: 127.0.0.1:9222\r\nContent-Length: 0\r\n\r\n"
        );
    }

    #[tokio::test]
    async fn gives_up_when_the_port_never_opens() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        drop(l);
        let mut spec = programs::browser(&Config::from_lookup(|_| None).unwrap());
        spec.argv = vec!["/bin/true".into()];
        spec.user = None;
        // The desktop user's home is /root, which CI runners cannot enter.
        spec.directory = None;
        let b = Browser::with(port, Some(spec), Duration::from_millis(600));
        let t = std::time::Instant::now();
        let err = b.reach().await.unwrap_err();
        assert!(err.contains("DevTools port"), "{err}");
        assert!(t.elapsed() >= Duration::from_millis(600));
    }

    #[test]
    fn client_frames_are_masked() {
        let f = client_text_frame(b"hi");
        assert_eq!(f[0], 0x81);
        assert_eq!(f[1], 0x80 | 2);
        let mask = &f[2..6];
        assert_eq!([f[6] ^ mask[0], f[7] ^ mask[1]], *b"hi");
    }

    /// A DevTools endpoint that quits on `Browser.close`, or never when
    /// `quit` is false. Returns its port and the commands it got.
    async fn fake_chromium(quit: bool) -> (u16, Arc<std::sync::Mutex<Vec<String>>>) {
        use axum::extract::ws::{Message, WebSocketUpgrade};
        let got: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let done = Arc::new(tokio::sync::Notify::new());
        let (record, signal) = (got.clone(), done.clone());
        let app = axum::Router::new()
            .route(
                "/json/version",
                axum::routing::get(move || async move {
                    axum::Json(serde_json::json!({
                        "webSocketDebuggerUrl": format!("ws://127.0.0.1:{port}/devtools/browser/b1")
                    }))
                }),
            )
            .route(
                "/devtools/browser/b1",
                axum::routing::get(move |ws: WebSocketUpgrade| async move {
                    ws.on_upgrade(move |mut ws| async move {
                        if let Some(Ok(Message::Text(t))) = ws.recv().await {
                            record.lock().unwrap().push(t.to_string());
                            if quit {
                                signal.notify_one();
                            }
                        }
                    })
                }),
            );
        tokio::spawn(async move {
            axum::serve(l, app)
                .with_graceful_shutdown(async move { done.notified().await })
                .await
                .unwrap()
        });
        (port, got)
    }

    #[tokio::test]
    async fn close_sends_browser_close_and_waits() {
        let (port, got) = fake_chromium(true).await;
        assert!(close(port, Duration::from_secs(5)).await);
        let got = got.lock().unwrap().clone();
        assert_eq!(got.len(), 1);
        let v: Value = serde_json::from_str(&got[0]).unwrap();
        assert_eq!(v["method"], "Browser.close");
        assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());
    }

    #[tokio::test]
    async fn close_without_chromium_returns_at_once() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        drop(l);
        let t = tokio::time::Instant::now();
        assert!(!close(port, Duration::from_secs(5)).await);
        assert!(t.elapsed() < Duration::from_secs(1));
    }

    #[tokio::test]
    async fn close_gives_up_after_the_timeout() {
        let (port, _) = fake_chromium(false).await;
        let t = tokio::time::Instant::now();
        assert!(!close(port, Duration::from_millis(600)).await);
        assert!(t.elapsed() < Duration::from_secs(2));
    }
}
