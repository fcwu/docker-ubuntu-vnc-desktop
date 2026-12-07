## 1. vncd

- [x] 1.1 Remove `ssl_port`, `ssl_cert` and `ssl_key` from `Config`; add `removed_https_warning()` for a set `SSL_PORT`; verify unit tests for no warning by default, a warning naming the README section when `SSL_PORT` is set, and that `SSL_PORT=https` no longer fails
- [x] 1.2 Remove the TLS listener from `start_listeners` and log the warning at startup
- [x] 1.3 Remove `rustls` and `axum-server` from `Cargo.toml` and `Cargo.lock`; `grep -riE 'rustls|tls' vncd/src vncd/Cargo.toml` finds nothing

## 2. Docs

- [x] 2.1 README: replace the SSL section with "Running behind a reverse proxy" (Caddy, nginx with WebSocket upgrade headers, Cloudflare Tunnel, `RELATIVE_URL_ROOT`), drop `SSL_*` from the table, point the clipboard section at it
- [x] 2.2 ARCHITECTURE.md, DEVELOPMENT.md and the `Makefile` (`run`, `gen-ssl`) no longer mention `SSL_PORT`

## 3. Checks

- [x] 3.1 `make test` and `make lint` pass; `openspec validate remove-builtin-https` passes
- [ ] 3.2 Build `ubuntu:24.04` + `xfce4`, run it behind Caddy with `tls internal`, open it over HTTPS in Chrome: VNC connects and the clipboard syncs; screenshot under `screenshots/`
- [x] 3.3 Container with `SSL_PORT=443` logs the warning and serves HTTP
