## 1. Routes

- [x] 1.1 Tests: `/json/version` and `/json/new` at the root are proxied with the password; a WebSocket on `/devtools/browser/<id>` works; 401 without credentials; 404 with the agent API off
- [x] 1.2 `web.rs`: add `/json`, `/json/{*rest}` and `/devtools/{*rest}` to the agent routes
- [x] 1.3 Tests: `token` opens Browser API paths, is not forwarded, and is refused elsewhere; accept it in `require_access` and strip it in the proxy
- [x] 1.4 `cargo fmt`, `clippy -D warnings`, `cargo test`

## 2. Docs and check

- [x] 2.1 README.md and README.zh-TW.md: Browser API section with Playwright MCP, agent-browser and plain CDP
- [x] 2.2 Image check: agent-browser with `http://` and no password, and with `?token=` and `WEB_PASSWORD`
