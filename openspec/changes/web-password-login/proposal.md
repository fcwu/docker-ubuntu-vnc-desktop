## Why

The web side of the container has no usable password protection (issue #344). `HTTP_PASSWORD` uses the browser's basic-auth popup, which needs the desktop user's name and has no log out, and `VNC_PASSWORD` uses classic VNC authentication (8 characters, DES), which noVNC asks for after the page loads. With only `VNC_PASSWORD` set, the page and the HTTP and agent APIs are open to anyone who reaches the port.

## What Changes

- New `WEB_PASSWORD`: the single password of the web side. It guards the web page, the VNC WebSocket and every `/api/` path. `HTTP_PASSWORD` stays as its alias; `WEB_PASSWORD` wins when both are set.
- `vncd` serves a DeskDuet login page with one password field. A correct password starts a session held in `vncd`'s memory and sent as an `HttpOnly`, `SameSite=Strict` cookie. A session ends after 7 days without use, on log out, and when the container restarts.
- Scripts and agents send `Authorization: Bearer <password>`; basic auth with any user name keeps working.
- Failed logins are slowed down and limited per client address.
- **BREAKING**: the browser's basic-auth popup goes away; a request without a session gets the login page or 401 without `WWW-Authenticate: Basic`. The basic-auth user name is no longer checked.
- The VNC WebSocket bridge does the VNC authentication with the VNC server itself, so the browser never asks for `VNC_PASSWORD`. `vncUsername` leaves `/api/state`.
- `VNC_PASSWORD` only guards port 5900 for VNC viewers. The README says it is weak and that port 5900 should stay unpublished or bound to localhost.
- The dock settings get "Log out" when a web password is set.
- `vncd` logs a warning at start when no web password is set, stronger when `AGENT_API` is on.
- `WEB_PASSWORD` is kept out of the environment of desktop processes.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-gateway`: web password, login page, sessions, bearer access and log out replace HTTP basic authentication; the VNC WebSocket bridge authenticates to the VNC server; `/api/state` drops `vncUsername`; the dock gets "Log out".
- `desktop-runtime`: `VNC_PASSWORD` is described for VNC viewers on port 5900 only; `WEB_PASSWORD` joins the secrets that desktop processes do not inherit.

## Impact

- `vncd/src/web.rs`: replaces `BasicAuth` and `require_auth` with session and bearer checks, adds the login, log-out and login page handlers, and adds the RFB handshake in the `/websockify` bridge.
- `vncd/src/rfb/`: client side of VNC authentication and Apple Remote Desktop authentication (wayvnc in `labwc` offers only that with a password).
- `vncd/src/config.rs`: `WEB_PASSWORD`, alias handling and the secrets list.
- `frontend/`: login page, "Log out" in `vncd-dock.js`, removal of the user name fill-in in `vncd-hook.js`.
- `README.md`, `README.zh-TW.md`: `WEB_PASSWORD`, the `HTTP_PASSWORD` alias, bearer use with `claude mcp add`, the limits of `VNC_PASSWORD`.
- New Rust dependencies for Apple Remote Desktop authentication (big-integer Diffie-Hellman, MD5, AES-128).
