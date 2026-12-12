# Architecture of the container

## Components

- An Ubuntu or Debian base system with TigerVNC's Xvnc, a desktop (Xfce or GNOME) and Chromium; or, on Ubuntu 26.04, a Wayland desktop with Xwayland, PipeWire and ffmpeg instead of Xvnc: labwc with wayvnc and waybar in the `labwc` flavor, GNOME Shell in the `gnome` flavor
- `vncd`, a static Rust binary at `/usr/local/bin/vncd`, which is the entrypoint
- noVNC from an upstream release, served as static files
- A small static web client (`frontend/`) that wraps noVNC

`vncd` takes over what the previous image spread over tini, supervisord, nginx, Python websockify and a Flask backend.

```
browser ──HTTP/WS──▶ vncd :80 / :6081   (plain HTTP; TLS ends at a reverse proxy in front)
                      ├─ static files  /usr/local/lib/web/frontend
                      ├─ /websockify   ──TCP──▶ Xvnc :5900 (X server :1 and VNC server)
                      ├─ /api/*        state, health, reset, clipboard, type
                      └─ supervisor    Xvnc, desktop session, conf.d programs
vncd 127.0.0.1:6079 ── /api/health without authentication, for HEALTHCHECK
```

The `labwc` flavor swaps the X server for a Wayland compositor and adds a media path:

```
browser ──HTTP/WS──▶ vncd :80
                      ├─ /websockify   ──TCP──▶ wayvnc :5900 ──▶ labwc (headless, pixman)
                      ├─ /api/webrtc   SDP offer/answer over WebSocket
                      └─ supervisor    dbus-daemon, pipewire, wireplumber, pipewire-pulse, labwc, wayvnc
browser ◀──UDP 8443── vncd (str0m, ICE-lite, one socket for every peer)
                        ├─ screencopy frames ──▶ ffmpeg libx264 ──▶ H.264
                        └─ vncd sink monitor ──▶ ffmpeg libopus ──▶ Opus
```

The `gnome` flavor on Ubuntu 26.04 runs GNOME Shell on Wayland. GNOME has no VNC server of its own, so `vncd` serves RFB itself from the picture of a Mutter screen cast:

```
browser ──HTTP/WS──▶ vncd :80
                      ├─ /websockify   ──TCP──▶ vncd RFB :5900
                      ├─ /api/webrtc   as in labwc
                      └─ supervisor    system and session D-Bus, vncd logind, pipewire, wireplumber,
                                       pipewire-pulse, gnome-shell --headless, gnome-settings-daemon
vncd ──D-Bus──▶ Mutter RemoteDesktop + ScreenCast (virtual monitor)
       ├─ PipeWire node ──▶ gst-launch pipewiresrc ──▶ BGRx frames ──▶ RFB, WebRTC, agent
       ├─ keys, pointer, clipboard ──▶ Mutter
       └─ text, window list ──▶ shell extension vncd@fcwu.github.io
```

`vncd` serves plain HTTP only. HTTPS is the job of a reverse proxy in front of the container (Caddy, nginx, Traefik, Cloudflare Tunnel). The web client builds its WebSocket URL from the page URL, so a page served over `https://` connects with `wss://` through the same proxy.

## Startup

1. Read the environment variables (see README).
2. Prepare the desktop user: create the account, set its password, copy default settings from `/root`, create the VNC password file. For GNOME, remove `/run/systemd/seats` so GNOME Shell does not look for logind.
3. Start the listeners, then the programs in priority order: Xvnc (waits until `/tmp/.X11-unix/X1` exists), for GNOME a system D-Bus daemon (waits for its socket), the desktop session, then programs from `/etc/supervisor/conf.d/*.conf`.

In the `labwc` flavor the programs are a session D-Bus daemon, PipeWire with WirePlumber and pipewire-pulse, labwc (waits until its Wayland socket exists) and wayvnc, all as the desktop user. labwc's autostart starts the wallpaper and waybar. Once labwc is up, `vncd` binds the WebRTC UDP port, connects its clipboard and input method threads to labwc and sets the screen size with `wlr-randr`.

In the `gnome` flavor on Ubuntu 26.04 the programs are a system D-Bus daemon, `vncd logind`, a session D-Bus daemon, PipeWire with WirePlumber and pipewire-pulse, `gnome-shell --headless --wayland` (waits until its Wayland socket exists) and six settings daemons. `vncd logind` is a small stand-in for systemd-logind on the system bus: GNOME Shell asks it for its session and for inhibitor locks, and it answers that the session is active and that suspend and power off are not available. The session bus lets root connect, so `vncd` can talk to Mutter. Once the programs run, `vncd` opens a remote desktop session with a virtual monitor; it reopens it when GNOME Shell restarts. Mutter starts Xwayland with a new cookie file each time, and `vncd` keeps a link to the newest one at `$XDG_RUNTIME_DIR/vncd-xauthority` for the settings daemons and extra programs.

## Process supervision

`vncd` is PID 1 and a child subreaper. It reaps every exited process, including orphans of desktop applications. Each supervised program runs in its own session; a program that exits is restarted with a backoff of 1 to 10 seconds, and its process group is killed so leftovers do not pile up. On SIGTERM the programs are stopped in reverse priority order, SIGTERM first and SIGKILL after 5 seconds.

## Resizing

The web client asks for every resize through `api/reset?w=W&h=H` with the size of its noVNC frame: once when the page opens, when the "Fit desktop to window" button is clicked, and, unless the "Resize desktop with window" setting is off, when the browser window has kept a new size for 500 ms. The setting is kept in the browser's `localStorage` (`vncd.autoResize`), which the client page and the noVNC frame share as they have the same origin. The client sends one request at a time, skips a size noVNC already shows, and waits while the page is hidden. With `RESOLUTION` set it sends none.

Xvnc changes its screen size through RANDR and tells VNC clients the new size (ExtendedDesktopSize), so a resize keeps the desktop session, its windows and the VNC connection. For `api/reset?w=W&h=H`, `vncd` runs `xrandr`: it adds a mode `WxH` to the output if there is none and selects it with `--output --mode`, without `--fb`. GNOME's mutter sometimes puts the output back to its preferred mode right after such an outside change, so `vncd` checks the size 1.5 seconds later and sets it again, up to three times. If that fails, it restarts the X group at the new size. VNC clients cannot resize the screen themselves (`-AcceptSetDesktopSize=0`), so the size in `api/state` stays the real one. Xvfb could not do this: its RANDR maximum is its start size and it has a single mode.

In the `labwc` flavor `vncd` sets a custom mode on labwc's headless output with `wlr-randr`, and wayvnc tells VNC clients the new size; wayvnc runs with `--disable-resizing`. After labwc restarts, its output starts at 1280x720 again, so `vncd` sets the current size once labwc is healthy.

In the `gnome` flavor on Ubuntu 26.04 the size of the virtual monitor is the size `vncd` asks for in the screen cast's caps. A resize restarts the `gst-launch` reader with new caps; Mutter changes the monitor and keeps the windows, and `vncd`'s RFB server tells its clients the new size (DesktopSize or ExtendedDesktopSize). VNC clients cannot resize the screen themselves.

## Web client

On load the client polls `api/state`. Unless `RESOLUTION` is set, the first poll calls `api/reset` with the window size. noVNC runs in an iframe with automatic reconnect; a module injected into noVNC's `vnc.html` reports the connection state to the client, which reloads noVNC if it stays disconnected.

`vncd-dock.js`, imported by the injected module, hides noVNC's side control bar and shows a floating dock at the top center instead. Each dock control clicks the matching noVNC button, or one the injected module adds (sound, fit to window), or changes the matching noVNC settings input and fires `change`, so noVNC keeps its own state and storage. The dock hides two seconds after the pointer leaves it; hover is decided from layout boxes on every pointer move and checked again before hiding, because the dock slides in with a transform. Dock buttons cancel `mousedown` so they do not take keyboard focus from noVNC or the input method field.

`vncd-bar.js`, loaded by `index.html` before `app.js`, shows the top bar above the noVNC frame when the page URL has `?bar=` or `TOP_BAR` is set. `app.js` hands it every `/api/state` answer as a `vncd:state` event and loads the frame with `vncd_bar=1` when a bar or `none` is chosen, which hides the dock. The bar is in the outer page so the frame, and so the desktop, is sized below it, and so a host page that embeds DeskDuet talks to it with `postMessage`. Who controls the desktop is one state in `vncd/src/control.rs`; the `person` mode is the agent pause.

The clipboard bypasses RFB: the channel predates Xvnc, when x11vnc dropped the text noVNC sends with the Extended Clipboard extension and sent desktop text as Latin-1. The same injected module talks to `api/clipboard` instead. In `vncd` a thread connected to `:1` with x11rb watches `CLIPBOARD` through XFIXES, reads it as `UTF8_STRING` and publishes it; text from a browser makes `vncd` the owner of `CLIPBOARD` and `PRIMARY`. The client writes desktop text to the browser clipboard and reads the browser clipboard when the VNC view gains focus (async Clipboard API, secure contexts only), and the noVNC clipboard panel uses the same channel.

Typing with the browser's input method also bypasses RFB. The injected module moves noVNC's `Keyboard` from the canvas to a transparent text field, because a browser starts its input method only in an editable element. Keys outside a composition reach noVNC's handlers unchanged; composing keys (`isComposing` or `keyCode` 229) are left to the browser, which shows the composition in the field at the last pointer position. Committed text goes to `api/type`, and key events wait until it has been typed so the order holds. Unicode keysyms over RFB would not work: Xvnc binds each unknown keysym to a free keycode for good and fails once a few dozen are taken. The bridge is not installed on touch devices, where noVNC's own keyboard field takes the input.

## VNC server in the GNOME Wayland flavor

`rfb/` implements RFB 3.3 to 3.8 with security None or VNC authentication (`VNC_PASSWORD`, of which only the first 8 characters count) and the Raw and ZRLE encodings. Mutter's screen cast has no damage information, so for an incremental update `vncd` compares the new frame with the last one it sent to that client in 64x64 tiles and sends the tiles that differ, merged into rows. Every client gets its own ZRLE stream and pixel format; frames are shared. Keys go to Mutter as keysyms, pointer buttons as Linux button codes and wheel buttons 4 to 7 as discrete scroll steps. Clipboard text goes through the clipboard hub, as Latin-1 cut text or, with the Extended Clipboard extension, UTF-8.

Mutter drops keysyms that its keymap has no key for. For `api/type` and the agent API, `vncd` types characters a US layout has as keys and commits the rest through GNOME Shell's input method with its shell extension `vncd@fcwu.github.io`, which also lists windows with their geometry. The extension owns `io.github.fcwu.Vncd` on the session bus.

## WebRTC on Wayland

`vncd` binds one UDP socket on `WEBRTC_PORT` and runs [str0m](https://github.com/algesten/str0m) as an ICE-lite, send-only endpoint. `/api/webrtc` takes the browser's SDP offer and answers with a single host candidate: `WEBRTC_HOST`, or the host of the request's `Host` header resolved to an address. Datagrams are routed to peers by their ICE credentials; anything else is dropped. The endpoint refuses cross-site requests and sits behind `WEB_PASSWORD`.

In the `gnome` flavor on Ubuntu 26.04 the frames come from the screen cast instead of wlr-screencopy; the rest is the same.

While at least one peer is connected, a capture thread copies the screen through wlr-screencopy with damage tracking, at most 30 frames a second, and feeds one `ffmpeg` (`libx264`, `ultrafast`, `zerolatency`, constrained baseline) through stdin; access units are split at their AUD and written to every peer. After a change it sends two more frames, because the browser shows a picture only once the next one arrives; an idle screen repeats its last frame every second. Video packets carry `playout-delay` 0. A second `ffmpeg` reads the monitor of PipeWire's `vncd` null sink and writes Opus in Ogg. A size change or a keyframe request restarts the video encoder; both stop when the last peer leaves.

The web client puts a `<video>` over the noVNC canvas that lets pointer events through, so input still goes to noVNC. It falls back to the VNC picture when the stream is not playing after 5 seconds or drops, and `?webrtc=0` turns it off. Sound starts muted; a button in the control bar turns it on.

## File upload

The injected module also handles files dropped onto the VNC view: drag events go to the iframe under the pointer. It posts each file to `api/upload` with `XMLHttpRequest` for upload progress. `vncd` streams the body into a hidden temporary file in the home directory, gives it to the desktop user, then hard-links it to the first free name (`name`, `name (1).ext`, ...); `link` fails on an existing name, so nothing is overwritten and a partial upload never appears under its real name. The endpoint has no body limit. It answers 415 unless the content type is `application/octet-stream` and 403 when `Sec-Fetch-Site` marks the request as cross-site, so a page on another site cannot upload through the user's browser.

## HTTP API

| Path | Response |
|------|----------|
| `api/state?id=N` | `{"code":200,"data":{"id","width","height","config":{"fixedResolution","sizeChangedCount","webrtcAvailable","vncUsername"}}}`, waits up to 30 s when `id` is current; `vncUsername` only in `labwc` with `VNC_PASSWORD` |
| `api/health` | `success` (200) or `unhealthy` (503) |
| `api/reset?w=W&h=H` | Restarts the desktop at WxH, `{"code":200}` once healthy |
| `resize` | Resets `sizeChangedCount` and redirects to the client |
| `api/webrtc` | WebSocket: SDP offer in, SDP answer or `{"error"}` out, both as JSON (Wayland desktops only) |
| `api/clipboard` | WebSocket: `{"text","initial"}` from the desktop, `{"text"}` to it |
| `api/upload?name=N` | POST, body `application/octet-stream`: stores the file in the desktop user's home, `{"code":200,"data":{"name"}}` |
| `api/type` | POST `{"text"}`, at most 4096 characters: typed into the focused window through XTEST, in `labwc` through the input method or a virtual keyboard, in GNOME on Wayland through keysyms and the shell extension, `{"code":200}` when done |
| `websockify` | WebSocket bridge to the VNC server |
| `api/screenshot?max_width=W&max_height=H` | PNG of the screen, scaled down to fit; `X-Screen-Width`/`X-Screen-Height` (agent API) |
| `api/input` | POST `{"actions":[...]}`: pointer, keys and text through XTEST (agent API) |
| `api/windows` | `{"code":200,"data":{"active","windows":[{"id","title","class","x","y","width","height"}]}}`; geometry is `null` in `labwc` (agent API) |
| `api/mcp` | MCP Streamable HTTP endpoint without sessions, tools for the same operations (agent API) |

The agent API paths answer 404 when `AGENT_API=false`, refuse requests whose `Origin` is another site (403) and POST bodies that are not `application/json` (415). `api/type` is always served; like `api/upload` it refuses requests whose `Sec-Fetch-Site` is not `same-origin` or `none` (403), so it works behind a proxy that rewrites `Host`, and bodies that are not `application/json` (415).

All paths are also served under `/RELATIVE_URL_ROOT/`, and any path ending in `/websockify` reaches the bridge.

## Agent API

`agent.rs` holds what does not need X: the input actions and their validation, xdotool key names, pixel conversion, scaling and PNG encoding. `xagent.rs` implements the `Agent` trait on `:1`, `wlagent.rs` on labwc. Each call opens its own x11rb connection on the blocking thread pool, so a restarted X server needs no recovery, and a mutex keeps two agents from interleaving input. Screenshots use `GetImage` on the root window. Input goes through XTEST; characters that no keycode produces (Chinese, for example) are typed through spare keycodes bound with `ChangeKeyboardMapping` for the duration of the call and cleared afterwards, as `xdotool type` does. The window list reads `_NET_CLIENT_LIST`, `_NET_ACTIVE_WINDOW`, `_NET_WM_NAME` and `WM_CLASS`. `mcp.rs` answers one JSON-RPC message per POST.

In the `labwc` flavor each agent call opens its own Wayland connection. Screenshots come from wlr-screencopy. Pointer input goes through the wlr virtual pointer. Keys and text go through a virtual keyboard with a keymap generated for the call (`wlkeys.rs`): each keysym gets its own keycode at level 1, named keys keep their usual codes, and characters use only keycodes that type characters on a US layout, since Chromium drops a CJK character on `KEY_ESC`. wlroots does not derive the modifier state of a virtual keyboard from its keys, so `vncd` sends it. `api/type` commits the text through input-method-v2 when the focused program has text input enabled (foot and Chromium do; Xwayland programs do not) and otherwise uses the virtual keyboard; either way it first waits until 50 ms after the last bytes a VNC client sent, because VNC keys reach labwc through wayvnc with no order against `vncd`. The window list comes from wlr-foreign-toplevel, which has no window geometry.

In the `gnome` flavor on Ubuntu 26.04 (`gnome/agent.rs`) screenshots are the latest screen cast frame, input goes through Mutter's remote desktop session, and text and the window list go through the shell extension, as described under the VNC server.
