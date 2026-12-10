# Architecture of the container

## Components

- An Ubuntu or Debian base system with TigerVNC's Xvnc, a desktop (Xfce or GNOME) and Chromium
- `vncd`, a static Rust binary at `/usr/local/bin/vncd`, which is the entrypoint
- noVNC from an upstream release, served as static files
- A small static web client (`frontend/`) that wraps noVNC

`vncd` takes over what the previous image spread over tini, supervisord, nginx, Python websockify and a Flask backend.

```
browser ──HTTP/WS──▶ vncd :80 / :6081   (plain HTTP; TLS ends at a reverse proxy in front)
                      ├─ static files  /usr/local/lib/web/frontend
                      ├─ /websockify   ──TCP──▶ Xvnc :5900 (X server :1 and VNC server)
                      ├─ /api/*        state, health, reset, live.flv (ffmpeg x11grab), clipboard, type
                      └─ supervisor    Xvnc, desktop session, conf.d programs
vncd 127.0.0.1:6079 ── /api/health without authentication, for HEALTHCHECK
```

`vncd` serves plain HTTP only. HTTPS is the job of a reverse proxy in front of the container (Caddy, nginx, Traefik, Cloudflare Tunnel); the built-in TLS listener (`SSL_PORT`) was removed in v3, and a set `SSL_PORT` only logs a warning at startup. The web client builds its WebSocket URL from the page URL, so a page served over `https://` connects with `wss://` through the same proxy.

## Startup

1. Read the environment variables (see README).
2. Prepare the desktop user: create the account, set its password, copy default settings from `/root`, create the VNC password file. For GNOME, remove `/run/systemd/seats` so GNOME Shell does not look for logind.
3. Start the listeners, then the programs in priority order: Xvnc (waits until `/tmp/.X11-unix/X1` exists), for GNOME a system D-Bus daemon (waits for its socket), the desktop session, then programs from `/etc/supervisor/conf.d/*.conf`.

## Process supervision

`vncd` is PID 1 and a child subreaper. It reaps every exited process, including orphans of desktop applications. Each supervised program runs in its own session; a program that exits is restarted with a backoff of 1 to 10 seconds, and its process group is killed so leftovers do not pile up. On SIGTERM the programs are stopped in reverse priority order, SIGTERM first and SIGKILL after 5 seconds.

## Resizing

Xvnc changes its screen size through RANDR and tells VNC clients the new size (ExtendedDesktopSize), so a resize keeps the desktop session, its windows and the VNC connection. For `api/reset?w=W&h=H`, `vncd` runs `xrandr`: it adds a mode `WxH` to the output if there is none and selects it with `--output --mode`, without `--fb`. GNOME's mutter sometimes puts the output back to its preferred mode right after such an outside change, so `vncd` checks the size 1.5 seconds later and sets it again, up to three times. If that fails, it restarts the X group at the new size. VNC clients cannot resize the screen themselves (`-AcceptSetDesktopSize=0`), so the size in `api/state` stays the real one. Xvfb could not do this: its RANDR maximum is its start size and it has a single mode.

## Web client

On load the client polls `api/state`. Unless `RESOLUTION` is set, the first poll calls `api/reset` with the window size. noVNC runs in an iframe with automatic reconnect; a module injected into noVNC's `vnc.html` reports the connection state to the client, which reloads noVNC if it stays disconnected.

The clipboard bypasses RFB: the channel predates Xvnc, when x11vnc dropped the text noVNC sends with the Extended Clipboard extension and sent desktop text as Latin-1. The same injected module talks to `api/clipboard` instead. In `vncd` a thread connected to `:1` with x11rb watches `CLIPBOARD` through XFIXES, reads it as `UTF8_STRING` and publishes it; text from a browser makes `vncd` the owner of `CLIPBOARD` and `PRIMARY`. The client writes desktop text to the browser clipboard and reads the browser clipboard when the VNC view gains focus (async Clipboard API, secure contexts only), and the noVNC clipboard panel uses the same channel.

Typing with the browser's input method also bypasses RFB. The injected module moves noVNC's `Keyboard` from the canvas to a transparent text field, because a browser starts its input method only in an editable element. Keys outside a composition reach noVNC's handlers unchanged; composing keys (`isComposing` or `keyCode` 229) are left to the browser, which shows the composition in the field at the last pointer position. Committed text goes to `api/type`, and key events wait until it has been typed so the order holds. Unicode keysyms over RFB would not work: Xvnc binds each unknown keysym to a free keycode for good and fails once a few dozen are taken. The bridge is not installed on touch devices, where noVNC's own keyboard field takes the input.

Video mode needs ffmpeg, which is installed only with the build argument `VIDEO=true`; `vncd` looks for `ffmpeg` on `PATH` at startup and reports it as `videoAvailable`. With `?video` the client also plays `api/live.flv` (H.264 + MP3 from ffmpeg) with flv.js over the invisible VNC canvas, so input still goes through VNC. ffmpeg is stopped when the client disconnects or stops reading.

## File upload

The injected module also handles files dropped onto the VNC view: drag events go to the iframe under the pointer. It posts each file to `api/upload` with `XMLHttpRequest` for upload progress. `vncd` streams the body into a hidden temporary file in the home directory, gives it to the desktop user, then hard-links it to the first free name (`name`, `name (1).ext`, ...); `link` fails on an existing name, so nothing is overwritten and a partial upload never appears under its real name. The endpoint has no body limit. It answers 415 unless the content type is `application/octet-stream` and 403 when `Sec-Fetch-Site` marks the request as cross-site, so a page on another site cannot upload through the user's browser.

## HTTP API

| Path | Response |
|------|----------|
| `api/state?id=N&video=bool` | `{"code":200,"data":{"id","width","height","config":{"fixedResolution","sizeChangedCount","videoAvailable"}}}`, waits up to 30 s when `id` is current |
| `api/health` | `success` (200) or `unhealthy` (503) |
| `api/reset?w=W&h=H` | Restarts the desktop at WxH, `{"code":200}` once healthy |
| `resize` | Resets `sizeChangedCount` and redirects to the client |
| `api/live.flv` | FLV stream of the screen |
| `api/clipboard` | WebSocket: `{"text","initial"}` from the desktop, `{"text"}` to it |
| `api/upload?name=N` | POST, body `application/octet-stream`: stores the file in the desktop user's home, `{"code":200,"data":{"name"}}` |
| `api/type` | POST `{"text"}`, at most 4096 characters: typed into the focused window through XTEST, `{"code":200}` when done |
| `websockify` | WebSocket bridge to the VNC server |
| `api/screenshot?max_width=W&max_height=H` | PNG of the screen, scaled down to fit; `X-Screen-Width`/`X-Screen-Height` (agent API) |
| `api/input` | POST `{"actions":[...]}`: pointer, keys and text through XTEST (agent API) |
| `api/windows` | `{"code":200,"data":{"active","windows":[{"id","title","class","x","y","width","height"}]}}` (agent API) |
| `api/mcp` | MCP Streamable HTTP endpoint without sessions, tools for the same operations (agent API) |

The agent API paths answer 404 unless `AGENT_API=true`, refuse requests whose `Origin` is another site (403) and POST bodies that are not `application/json` (415). `api/type` is always served; like `api/upload` it refuses requests whose `Sec-Fetch-Site` is not `same-origin` or `none` (403), so it works behind a proxy that rewrites `Host`, and bodies that are not `application/json` (415).

All paths are also served under `/RELATIVE_URL_ROOT/`, and any path ending in `/websockify` reaches the bridge.

## Agent API

`agent.rs` holds what does not need X: the input actions and their validation, xdotool key names, pixel conversion, scaling and PNG encoding. `xagent.rs` implements the `Agent` trait on `:1`; a Wayland backend would implement the same trait. Each call opens its own x11rb connection on the blocking thread pool, so a restarted X server needs no recovery, and a mutex keeps two agents from interleaving input. Screenshots use `GetImage` on the root window. Input goes through XTEST; characters that no keycode produces (Chinese, for example) are typed through spare keycodes bound with `ChangeKeyboardMapping` for the duration of the call and cleared afterwards, as `xdotool type` does. The window list reads `_NET_CLIENT_LIST`, `_NET_ACTIVE_WINDOW`, `_NET_WM_NAME` and `WM_CLASS`. `mcp.rs` answers one JSON-RPC message per POST.
