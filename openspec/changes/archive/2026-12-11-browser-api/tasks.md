## 1. DevTools port in the desktop

- [x] 1.1 Add `rootfs/etc/chromium.d/vncd-remote-debugging`, adding `--remote-debugging-port=9222` when `DESKDUET_BROWSER_API=1`
- [x] 1.2 Set `DESKDUET_BROWSER_API=1` on the desktop session programs and extra supervised programs when `AGENT_API` is on, with unit tests for both settings

## 2. Proxy

- [x] 2.1 Write `vncd/src/browser.rs` with the URL rewrite (scheme, host, URL root, `devtoolsFrontendUrl`) and unit tests
- [x] 2.2 Forward plain HTTP requests under `/api/browser/` to 127.0.0.1:9222 with `Host: 127.0.0.1:9222`, no `Origin`, `Authorization` or `Cookie`; test against a fake DevTools server
- [x] 2.3 Forward WebSocket upgrades, closing them when the web session ends; test with the fake server and a logout
- [x] 2.4 Start Chromium as the desktop user when the port is closed, one start at a time, 503 after 15 s; test the 503 path with a command that never opens the port
- [x] 2.5 Route `/api/browser/*` behind `agent_guard`; tests for 404 without `AGENT_API`, 401 without the password, 403 cross-site

## 3. Documentation

- [x] 3.1 Add a Browser API section to `README.md` and `README.zh-TW.md` with Playwright MCP and `connectOverCDP` examples and the note that CDP gives full browser control

## 4. Container verification

- [x] 4.1 In an `xfce4` container with `AGENT_API=true` and `WEB_PASSWORD`: Chromium from the menu answers on 127.0.0.1:9222 only; `/api/browser/json/version` through the web port has rewritten URLs; without `AGENT_API` port 9222 stays closed
- [x] 4.2 With no Chromium running, `/api/browser/json/version` opens a Chromium window on the desktop
- [x] 4.3 Connect Playwright MCP with `--cdp-endpoint` and `--cdp-header`, open a page and take a snapshot; the page shows over VNC. `--cdp-header "Authorization: Bearer <password>"` works
- [x] 4.4 Repeat 4.1 and 4.3 in a `labwc` container
