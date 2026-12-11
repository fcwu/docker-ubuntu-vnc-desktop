## Context

- Every image ships Chromium 156 (xtradeb on Ubuntu, the archive on Debian). `/usr/bin/chromium` is a shell wrapper that sources `/etc/chromium.d/*`; DeskDuet already installs `vncd-no-sandbox` and `vncd-wayland` there to add flags.
- Tried in an `xfce4` container: Chromium with the default profile and `--remote-debugging-port=9222` answers `/json/version` on 127.0.0.1. The Chrome 136 rule that refuses remote debugging on the default profile applies to Google Chrome builds, not to this Chromium.
- The agent endpoints (`/api/screenshot`, `/api/input`, `/api/windows`, `/api/mcp`) sit behind `agent_guard` in `web.rs`: 404 without `AGENT_API`, 403 when `Origin` names another host, 415 for a non-JSON `POST`. After `web-password-login` they are also behind `require_access`, and WebSocket handlers stop when the `Ended(SessionEnd)` extractor fires.
- Playwright MCP connects to an existing browser with `--cdp-endpoint` and sends extra headers with `--cdp-header` (config key `browser.cdpHeaders`). Playwright's `connectOverCDP` accepts an `http://` endpoint, reads `/json/version` and then opens `webSocketDebuggerUrl`, sending the same headers to both.

## Goals / Non-Goals

**Goals:**
- An agent that can reach the web port drives the Chromium window the user sees, with Playwright MCP or any CDP client, using the web password.
- No extra port to publish and no extra password.

**Non-Goals:**
- Browser tools inside `/api/mcp` (decided: use Playwright MCP).
- The accessibility tree of desktop programs (decided against: terminal commands cover most desktop work).
- An agent skill (decided against: the README covers what it would say).
- A separate browser profile for agents, or headless browsers.
- Firefox or other browsers.

## Decisions

### CDP only with AGENT_API, switched by an environment variable
A new `/etc/chromium.d/vncd-remote-debugging` adds `--remote-debugging-port=9222` when `DESKDUET_BROWSER_API=1`. `vncd` sets that variable on the desktop session programs and on extra supervised programs when `AGENT_API` is on, so every Chromium started from the session inherits it. Chromium binds the port to 127.0.0.1 by default; the flag file does not pass `--remote-debugging-address`, which headful Chromium ignores.
- Alternative: always on. Rejected: without `AGENT_API` nothing needs the port, and any process in the container could use it.
- The port is fixed at 9222 inside the container and is not a setting; it is never published.

### Path proxy under /api/browser
`/api/browser/*rest` forwards to `http://127.0.0.1:9222/<rest>` with the query string. Requests go to Chromium as raw HTTP/1.1 over `TcpStream`. For a WebSocket upgrade the proxy sends the upgrade request with the client's `Sec-WebSocket-*` headers, answers the client with Chromium's 101 and its `Sec-WebSocket-Accept`, takes the client connection with `hyper::upgrade::on` and splices the two with `copy_bidirectional` in a `tokio::select!` that also waits on the session end. Frames pass through unchanged. For plain HTTP it forwards method and body (the answers are small JSON) and copies status, `Content-Type` and body.
- Chromium checks `Host` and `Origin` on its DevTools server: `Host` must be an IP or `localhost`, and a WebSocket with an `Origin` needs `--remote-allow-origins`. The proxy sends `Host: 127.0.0.1:9222` and no `Origin`, so no `--remote-allow-origins` flag is needed; cross-site browser requests are already refused by `agent_guard`.
- `Authorization` and `Cookie` are not forwarded.
- Alternative: a `reqwest` client and a `tokio-tungstenite` WebSocket client. Rejected: more dependencies and message conversion for what is a byte splice; `hyper` and `hyper-util` are already in the build through `axum`.

### Rewriting WebSocket URLs
JSON answers (`Content-Type: application/json`) are parsed and every string value starting with `ws://127.0.0.1:9222/` becomes `<scheme>://<Host><root>/api/browser/` plus the rest, where `<Host>` is the request's `Host` header, `<root>` is the `RELATIVE_URL_ROOT` path and `<scheme>` is `wss` with `X-Forwarded-Proto: https`, else `ws`. `devtoolsFrontendUrl` holds `ws=127.0.0.1:9222/...` without a scheme; it is rewritten the same way so the DevTools front end, if anyone opens it, also goes through the proxy.

### Starting Chromium on demand
Before forwarding, the proxy tries to connect to 127.0.0.1:9222. On failure it takes a `tokio::sync::Mutex`, checks again, and starts `/usr/bin/chromium` as the desktop user with the environment of an extra supervised program (`extra_program_env`) plus `DESKDUET_BROWSER_API=1`. It then polls the port every 200 ms for up to 15 s. The child is not supervised: the user may close the window, and the next request starts it again. A task waits on the child so it does not linger as a zombie.
- If a Chromium without the flag already runs (for example one started with another `--user-data-dir`), the new process hands its URL to that one and exits, and the port never opens: the answer is 503 with "Chromium did not open its DevTools port; close Chromium and try again".

### Same gate as the other agent endpoints
The routes go into the group behind `agent_guard`. Its 415 check only applies to `POST`, and the CDP HTTP endpoints use `GET` and `PUT`, so they pass. WebSocket handlers take the `Ended` extractor like `/websockify`.

## Risks / Trade-offs

- [CDP gives full control of the browser, including cookies and saved passwords of the profile] → Only with `AGENT_API`, which already allows typing into any program; the README says so next to the Browser API.
- [Playwright MCP's `--cdp-header` value format is not documented] → Its parser splits the value at the first colon, so `"Authorization: Bearer secret"` works; confirmed in the container test.
- [An agent closes the user's tabs or the window] → Expected with a shared browser; the window is visible over VNC.
- [Port 9222 taken by a program the user runs] → Chromium logs that it cannot bind and runs without CDP; the Browser API answers 503.

## Migration Plan

New paths only. Without `AGENT_API` nothing changes. Rollback is reverting the commit; no stored state.

## Open Questions

None.
