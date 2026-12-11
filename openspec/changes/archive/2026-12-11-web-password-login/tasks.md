## 1. Configuration

- [x] 1.1 Read `WEB_PASSWORD` with `HTTP_PASSWORD` as alias (empty counts as unset, `WEB_PASSWORD` wins with a log line) and add `WEB_PASSWORD` to `SECRET_VARS`; verify with config unit tests for each combination
- [x] 1.2 Log the open-web-side warning at start, the stronger one with `AGENT_API`; verify with a unit test on the message text

## 2. Sessions and access check

- [x] 2.1 Add the in-memory session store (create, lookup with renewal, 7-day idle expiry, end, cap, hourly sweep); verify with unit tests using a controllable clock
- [x] 2.2 Replace `BasicAuth`/`require_auth` with the access check accepting cookie, bearer and basic with any user name; verify with router tests that `/`, a static file, `/websockify`, `/api/state`, `/api/upload` and `/api/mcp` answer 401 without credentials and 200/upgrade with each credential form, and that no response has `WWW-Authenticate`
- [x] 2.3 Serve the embedded login page with 401 for unauthenticated page `GET`s; verify with a router test, also under `RELATIVE_URL_ROOT`
- [x] 2.4 Add `POST /api/login` (JSON, 204 with cookie attributes and `Path`, `Secure` from `X-Forwarded-Proto`, 401, 403, 404, 415); verify with router tests for each status and cookie attribute
- [x] 2.5 Add the per-address throttle (1-second floor, 429 after 10 failures in 15 minutes, bearer and basic failures counted); verify with tests using a paused tokio clock
- [x] 2.6 Add `POST /api/logout` that ends the session, clears the cookie and closes that session's WebSockets; verify with a test that an open `/api/clipboard` socket closes and the old cookie gets 401
- [x] 2.7 Add `webPassword` to `/api/state` and drop `vncUsername`; verify with the state API tests

## 3. RFB handshake in the bridge

- [x] 3.1 Add the RFB client handshake with None and VNC authentication; verify against `vncd`'s own RFB server in a unit test with and without a password, including a wrong password
- [x] 3.2 Add ARD client authentication; verify with a unit test against a local ARD server stub built from the same primitives and a known-answer check of the key derivation
- [x] 3.3 Present RFB 3.8 with only None to the browser and send a security failure with a reason when the server side fails; verify with a bridge test over a WebSocket client

## 4. Web client

- [x] 4.1 Build the login page `vncd/src/login.html` (one password field, dock style, inline CSS and script, wrong-password message, reload on success); verify in Chrome against a test container
- [x] 4.2 Remove the user-name fill-in from `vncd-hook.js`, add "Log out" to `vncd-dock.js` when `webPassword` is true, and reload the page on 401 from `/api/state` in `app.js`; verify in Chrome that log out returns to the login page

## 5. Documentation

- [x] 5.1 Update README.md and README.zh-TW.md: `WEB_PASSWORD`, `HTTP_PASSWORD` as alias, bearer with `claude mcp add --header`, throttle behind a proxy, and the limits of `VNC_PASSWORD` with port 5900 unpublished or bound to localhost; verify the examples by running them

## 6. Container verification

- [x] 6.1 Build the `xfce4`, `labwc` and `gnome` (26.04) images and check in each: login page, desktop with `VNC_PASSWORD` set and no noVNC prompt, log out, restart requires login, `env` in a desktop terminal has no `WEB_PASSWORD`, `HTTP_PASSWORD` alone behaves the same; record the results in the PR
- [x] 6.2 Check an MCP client with the bearer header against `/api/mcp` and without it (401); record the result in the PR
