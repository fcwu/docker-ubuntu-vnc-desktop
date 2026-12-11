## Why

An agent driving the desktop today sees only pixels: it takes a screenshot, guesses coordinates and clicks (issue #343). Most agent work happens in the web browser, where the Chrome DevTools Protocol (CDP) gives the page structure, element references and reliable clicks. Chromium is already in every image; it only needs to expose CDP, and `vncd` needs to let agents reach it through the web port with the same password as the rest of the agent API.

## What Changes

- With `AGENT_API=true`, Chromium started on the desktop listens for CDP on 127.0.0.1:9222 inside the container. Without `AGENT_API` it starts as before.
- `vncd` serves `/api/browser/...` as a proxy to that CDP endpoint: the HTTP discovery paths (`/json/version`, `/json/list`, ...) and the DevTools WebSockets. WebSocket URLs in the JSON answers point back at `/api/browser`, so a client that only knows the web port can follow them.
- When nothing listens on the CDP port, a request to `/api/browser` starts Chromium as the desktop user and waits for it; the window appears on the desktop. If Chromium does not open the port in time, the answer is 503.
- `/api/browser` follows the agent API rules: 404 without `AGENT_API`, the web password, 403 for cross-site requests. Its WebSockets close when the web session that opened them ends.
- The README shows how to connect Playwright MCP (`--cdp-endpoint` and `--cdp-header`) and Playwright's `connectOverCDP`.
- The MCP tools at `/api/mcp` stay as they are; browser tools come from Playwright MCP.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-gateway`: a new Browser API requirement for `/api/browser`.
- `desktop-runtime`: a new requirement that Chromium exposes CDP on 127.0.0.1 when `AGENT_API` is on.

## Impact

- `vncd/src/browser.rs` (new): CDP proxy, URL rewriting, starting Chromium.
- `vncd/Cargo.toml`: `hyper` and `hyper-util` as direct dependencies (already built through `axum`).
- `vncd/src/web.rs`: `/api/browser/*` routes behind `agent_guard` and the session end signal.
- `vncd/src/programs.rs`: the environment variable that tells the Chromium wrapper to turn on CDP, set on the desktop programs when `AGENT_API` is on.
- `rootfs/etc/chromium.d/vncd-remote-debugging` (new): adds `--remote-debugging-port=9222` when that variable is set.
- `README.md`, `README.zh-TW.md`: Browser API section.
- Built on the `web-password-login` change (PR #345) for the password check and session end, and stacked on `auto-reconnect` (PR #346).
