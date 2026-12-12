## 1. Config

- [x] 1.1 Test: only `HTTP_PASSWORD` set is a config error naming `WEB_PASSWORD`; both set uses `WEB_PASSWORD`; empty `HTTP_PASSWORD` is ignored
- [x] 1.2 `config.rs`: drop the alias, `http_password_ignored`, `ssl_port_set`, `x11vnc_args_set`, `REVERSE_PROXY_DOCS` and their warnings; `main.rs`: drop the warning calls
- [x] 1.3 Tests in `web.rs` use `WEB_PASSWORD`
- [x] 1.4 `cargo fmt`, `clippy -D warnings`, `cargo test`

## 2. Docs

- [x] 2.1 ARCHITECTURE.md: no `SSL_PORT` warning, `WEB_PASSWORD` instead of `HTTP_PASSWORD`
