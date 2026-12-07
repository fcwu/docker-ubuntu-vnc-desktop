## Why

`vncd` terminates TLS itself when `SSL_PORT` is set, with a certificate mounted at `/etc/nginx/ssl`. That pulls `rustls`, `ring` and `axum-server` into the binary, and it only covers the simplest case: no automatic certificates, no renewal, no HTTP/2 or HTTP/3, no SNI. Anyone exposing the desktop on a network already puts it behind Caddy, nginx, Traefik or Cloudflare Tunnel, which do all of that better. The project should do one thing, serve plain HTTP, and document how to put a reverse proxy in front.

## What Changes

- **BREAKING**: `vncd` no longer serves HTTPS. `SSL_PORT`, `SSL_CERT` and `SSL_KEY` are no longer read, and nothing listens on `SSL_PORT`.
- When `SSL_PORT` is still set, `vncd` logs a warning at startup that built-in HTTPS was removed, points to the README section on running behind a reverse proxy, and carries on serving plain HTTP on `HTTP_PORT`. It does not refuse to start, so an upgraded container keeps working on its HTTP port.
- The `rustls` and `axum-server` dependencies are removed from `vncd`.
- The README replaces the SSL section with a guide to running behind a reverse proxy (Caddy, nginx, Cloudflare Tunnel) and drops `SSL_*` from the environment variable table. `make run` and `make gen-ssl` stop using certificates.
- Plain HTTP on `HTTP_PORT`, the `/websockify` WebSocket and `RELATIVE_URL_ROOT` stay as they are; the client already derives `ws://` or `wss://` from the page URL, so it works unchanged behind a TLS proxy.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-gateway`: removes the HTTPS requirement, adds the `SSL_PORT` warning and a reverse-proxy requirement, and limits basic authentication to the HTTP port.

## Impact

- Code: `vncd/src/config.rs`, `vncd/src/main.rs`, `vncd/Cargo.toml` (and `Cargo.lock`), a test helper in `vncd/src/web.rs`.
- Users: containers started with `SSL_PORT` lose HTTPS on that port after upgrading and must add a reverse proxy. Released in v3.0.0 as a breaking change.
- Docs: `README.md`, `ARCHITECTURE.md`, `DEVELOPMENT.md`, `Makefile`.
