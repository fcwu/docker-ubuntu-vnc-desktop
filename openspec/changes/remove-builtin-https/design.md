## Context

`start_listeners` in `vncd/src/main.rs` binds plain HTTP on `HTTP_PORT` and 6081, the unauthenticated health port on 127.0.0.1:6079, and, when `SSL_PORT` is set and both PEM files exist, a `rustls` listener through `axum-server`. `Config` in `vncd/src/config.rs` carries `ssl_port`, `ssl_cert` and `ssl_key`. Nothing else in `vncd` or the web client knows about TLS: the client builds the WebSocket URL from `location.protocol`, `location.host` and the page path, so it uses `wss://` whenever the page itself came over HTTPS.

## Goals / Non-Goals

**Goals:**
- No TLS code or TLS crates in `vncd`.
- An upgrade with `SSL_PORT` still set tells the user what happened instead of failing silently.
- A documented, tested way to get HTTPS: a reverse proxy in front of the HTTP port.

**Non-Goals:**
- Shipping a reverse proxy in the image.
- Trusting `X-Forwarded-*` headers. `vncd` builds no absolute URLs and does no host or origin checks, so it needs none.

## Decisions

### Warn and keep running when `SSL_PORT` is set
Alternatives: fail at startup, or ignore the variable silently. Failing breaks every upgraded container even though plain HTTP would serve it fine, and HTTPS users who already published the HTTP port keep a working desktop. Ignoring it silently leaves users wondering why their HTTPS port refuses connections. A warning that names the removed variables and the README section is the cheapest signal. `SSL_CERT` and `SSL_KEY` alone do nothing useful, so only `SSL_PORT` triggers the warning; its value is no longer parsed, so `SSL_PORT=https` no longer fails startup.

The warning is computed in `Config` (`removed_https_warning()`) so it can be unit-tested, and logged from `main` after logging is set up.

### No proxy-specific code
Reverse proxies need nothing from `vncd` beyond what it does today: the WebSocket upgrade on `/websockify` and `/api/clipboard` is a normal HTTP/1.1 upgrade, and `RELATIVE_URL_ROOT` already serves every path under a prefix that a proxy forwards unchanged. The README examples forward the `Upgrade` and `Connection` headers explicitly for nginx; Caddy and Cloudflare Tunnel forward them by default.

## Risks / Trade-offs

- [Users relying on `SSL_PORT` lose HTTPS on upgrade] → Breaking change in v3.0.0 release notes, the startup warning, and the README guide.
- [Async Clipboard API needs a secure context] → Over a TLS proxy the page is a secure context, so automatic clipboard sync keeps working; verified through Caddy with `tls internal`.
