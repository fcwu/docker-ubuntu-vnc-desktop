## Context

- `web.rs` guards the public listeners (`HTTP_PORT` and 6081) with `BasicAuth`, a single `axum` middleware that compares `USER:HTTP_PASSWORD` in constant time. The health listener on 127.0.0.1:6079 has no auth.
- `/websockify` copies bytes between the WebSocket and 127.0.0.1:5900, so noVNC does the RFB security handshake itself and asks for `VNC_PASSWORD`.
- The VNC servers differ per flavor: Xvnc (X11) and `vncd`'s own RFB server (`gnome` on 26.04) offer VNC authentication; wayvnc (`labwc`) has no VNC authentication and, with `relax_encryption`, offers Apple Remote Desktop (ARD) authentication with user name and password.
- `vncd/src/rfb/` already has the server side of VNC authentication (`vnc_response`, DES with bit-reversed key bytes).
- Every page script and the noVNC iframe fetch relative URLs with `credentials: 'same-origin'`, so a cookie reaches every request and WebSocket without client changes.

## Goals / Non-Goals

**Goals:**
- One password check in front of every public path, with a session cookie for browsers and the password itself for scripts.
- The browser never sees a VNC password prompt in any flavor.

**Non-Goals:**
- Users, roles or several passwords.
- Persisting sessions across restarts (decided: restart means logging in again).
- Changing how port 5900 authenticates VNC viewers.
- Auto-reconnect and hiding noVNC's connect UI (issue #342).

## Decisions

### Session store in memory
A `Sessions` map from token to last use, behind a mutex, owned by `AppState`. Tokens are 32 bytes from the OS RNG, base64url. Lookup refreshes last use; entries idle for 7 days are dropped on lookup and by a sweep every hour. The map is capped at 10,000 entries, dropping the least recently used. Random bytes come from `getrandom`.
- Alternative: signed stateless tokens with a key file. Rejected: Doro chose re-login on restart, and logout would need a deny list anyway.

### One access check, three credential forms
The middleware accepts, in order: the `deskduet_session` cookie, `Authorization: Bearer`, `Authorization: Basic` (password part only). Unauthenticated `GET` for a non-API page path returns the login page (401); everything else returns a bare 401. `POST /api/login` and the login page bypass the check.
- The cookie `Path` is the root path with `RELATIVE_URL_ROOT`, derived the same way `rewrite_path` strips it.
- `Secure` is set from `X-Forwarded-Proto: https`; `vncd` itself serves only HTTP, so a TLS-terminating proxy is the only way the browser sees HTTPS.

### Login page embedded in the binary
`vncd/src/login.html` holds its CSS and script inline and is embedded with `include_str!` (it sits in `vncd/` because the Rust build only sees that directory), so it loads while every static file still needs a session. It posts JSON to `api/login` (relative, so it works under `RELATIVE_URL_ROOT`) and on 204 reloads the current URL. The page shows Traditional Chinese when the browser language is `zh`, English otherwise.

### Throttle per peer address
A map from peer IP to the failure times inside the last 15 minutes. A wrong password sleeps until 1 second after the request arrived before answering. The 11th failure inside the window answers 429 without comparing. Bearer and basic failures count too, since they are the same guess.
- Behind a reverse proxy every client shares the proxy's address, so one attacker can lock out others for 15 minutes. Accepted: `X-Forwarded-For` cannot be trusted without knowing the proxy, and the lockout ends by itself.

### Bridge terminates the RFB security handshake
The bridge connects to 5900, reads the server version, answers `RFB 003.008`, reads the offered security types and picks None (1), else VNC authentication (2), else ARD (30). After `SecurityResult` OK it speaks to the browser as an RFB 3.8 server with only None, waits for the browser's choice and sends `SecurityResult` OK, then copies bytes both ways; `ClientInit` and `ServerInit` pass through unchanged. On failure it sends the browser an empty security type list with a reason, the RFB 3.8 way to refuse a connection, and closes.
- VNC authentication reuses `vnc_response`.
- ARD: read generator, key length, prime and the server's public key; make a Diffie-Hellman key pair; MD5 of the shared secret is the AES-128-ECB key; encrypt 128 bytes (user name and password, each NUL-terminated and padded with random bytes to 64); send ciphertext and the client public key. Needs `num-bigint`, `md-5` and `aes`.
- Alternative: let the VNC servers accept unauthenticated local connections on a second socket. Rejected: Xvnc applies `SecurityTypes` to every listener and wayvnc has one listener.

### Log out closes live connections
Each session carries a `watch` channel. The WebSocket handlers (`/websockify`, `/api/clipboard`, `/api/webrtc`) select on it and close when the session ends, so a logged-out tab stops showing the desktop at once.

### Client changes
- `vncd-hook.js`: remove the `credentialsrequired` user-name fill-in; `vncUsername` is gone.
- `vncd-dock.js`: "Log out" in settings when `config.webPassword` is true; it posts `api/logout` and reloads the top page.
- A 401 from `/api/state` in `app.js` reloads the top page, which then shows the login page.

## Risks / Trade-offs

- [ARD implementation mistakes lock `labwc` users out of the web client] → unit test against values from a known exchange and test against real wayvnc in a `labwc` container.
- [Shared proxy address leads to lockout] → 15-minute window; documented in the README.
- [Existing setups that relied on the basic-auth popup see a new login page] → `HTTP_PASSWORD` keeps working as an alias, and basic credentials in scripts keep working.
- [Long-lived bearer use exposes the password in client config] → same exposure as basic auth today; the README tells users to pass it with an environment variable.

## Migration Plan

No data migration. Existing containers with `HTTP_PASSWORD` get the login page on upgrade. Rollback is the previous image.
