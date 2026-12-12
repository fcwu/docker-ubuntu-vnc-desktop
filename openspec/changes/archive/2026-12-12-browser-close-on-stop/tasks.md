## 1. Shutdown

- [x] 1.1 Tests: `close` sends `Browser.close` and waits for the port to close; returns at once with nothing listening; gives up after the timeout
- [x] 1.2 `browser::close` with a hand-written WebSocket frame; `main.rs` calls it before `stop_all` when the agent API is on
- [x] 1.3 `cargo fmt`, `clippy -D warnings`, `cargo test`
- [x] 1.4 Image check: cookie with `Max-Age` survives `docker stop` and `docker start` with a home volume

## 2. Docs

- [x] 2.1 README.md and README.zh-TW.md: keeping browser logins with a home volume
