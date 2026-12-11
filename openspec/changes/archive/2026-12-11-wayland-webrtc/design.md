## Context

`vncd` is PID 1. It supervises Xvnc and the desktop session, bridges `/websockify` to port 5900, and talks to the X display `:1` with x11rb for the clipboard (`xclip.rs`), the agent API (`xagent.rs`) and resizing through `xrandr` (`xrandr.rs`). Video mode runs `ffmpeg -f x11grab` and streams FLV over HTTP.

The three bases ship the Wayland pieces this change needs:

| Package | ubuntu:24.04 | ubuntu:26.04 | debian:13 |
|---------|--------------|--------------|-----------|
| labwc | 0.7.1 | 0.9.3 | 0.8.3 |
| wayvnc | 0.7.2 | 0.9.1 | 0.9.1 |
| wlr-randr | 0.3.0 | 0.4.1 | 0.4.1 |
| waybar | 0.9.24 | 0.15.0 | 0.12.0 |
| pipewire | 1.0.5 | 1.6.2 | 1.4.2 |
| ffmpeg | 6.1.1 | 8.0.1 | 7.1.6 |

## Goals / Non-Goals

**Goals:**
- A `labwc` image that starts with one `docker run`, behaves like the X11 flavors through VNC, and adds low-delay video with sound over WebRTC when one UDP port is published.
- One screen capture path in `vncd`, used by both WebRTC and the agent API.
- `vncd` stays a single static musl binary; encoding stays in an ffmpeg child process.
- The HTTP API, the MCP tools and the web client behave the same on every flavor, except where the section on the window list says otherwise.

**Non-Goals:** see the proposal.

## Decisions

### labwc on the headless backend
`vncd` starts labwc as the desktop user with `WLR_BACKENDS=headless`, `WLR_RENDERER=pixman`, `WLR_LIBINPUT_NO_DEVICES=1` and one headless output, `XDG_RUNTIME_DIR=/run/user/<uid>` and `WAYLAND_DISPLAY=wayland-0`. The pixman renderer needs no GPU and no `/dev/dri`. labwc's autostart runs waybar and the wallpaper. Xwayland starts on demand for X11 programs. Chromium runs with `--ozone-platform=wayland`.

The flavor is built on Ubuntu 26.04 only. Its labwc 0.9 and wayvnc 0.9 have every protocol and option this design uses; ubuntu:24.04 ships labwc 0.7.1 without the input method protocol, and one base keeps the CI matrix and the support burden small. `install-packages.sh` fails the build on any other base.

labwc was chosen over sway (tiling, unfamiliar to desktop users) and over Wayfire or KDE (heavier, need GPU or logind). It is a stacking window manager with a root menu and window decorations, close to the Xfce flavor.

Alternative considered: Xwayland inside labwc and keep every X11 code path. It would keep the code, but it is still X11 for every protocol `vncd` uses and would not prove the Wayland path that GNOME needs next.

### Process set per flavor
The supervisor gets a second process group for `labwc`, in this order: the session D-Bus daemon, PipeWire, WirePlumber, pipewire-pulse, labwc, then wayvnc once the Wayland socket exists. Restart, backoff and shutdown rules stay as they are. `/api/reset` restarts only labwc and wayvnc when the live resize fails.

### WayVNC replaces Xvnc on port 5900
wayvnc attaches to labwc and listens on all addresses, port 5900, so `/websockify` and outside VNC clients work unchanged. `vncd` passes `--disable-resizing`, so VNC clients cannot change the screen size. labwc's headless output starts at 1280x720, so `vncd` sets the configured size with `wlr-randr` before it reports the desktop healthy.

wayvnc does not offer VncAuth. When `VNC_PASSWORD` is set, `vncd` writes a wayvnc config with `enable_auth=true`, the desktop user's name, that password and `relax_encryption=true`. wayvnc then offers RSA-AES (types 5 and 129) and Apple Remote Desktop (type 30); without `relax_encryption` it offers only RSA-AES, which noVNC does not support (noVNC 1.7 supports type 6, RA2ne, not 5 or 129). noVNC picks Apple Remote Desktop, which needs a user name; `/api/state` gives the web client that name, so the user types only the password, as in the X11 flavors. TigerVNC and other native clients pick RSA-AES. wayvnc generates its RSA key itself, so no key file is needed.

### Wayland clients in vncd
`vncd` talks to labwc with `wayland-client` over several connections, each owned by the part that needs it:
- the clipboard thread keeps one for `zwlr_data_control_manager_v1`, the way `xclip.rs` keeps an X connection;
- the input method thread keeps one for `zwp_input_method_manager_v2`;
- the capture loop opens one for `zwlr_screencopy_manager_v1` while a WebRTC viewer is connected;
- each agent call opens its own for `zwlr_virtual_pointer_manager_v1`, `zwp_virtual_keyboard_manager_v1`, `zwlr_foreign_toplevel_manager_v1` or a screencopy frame, and closes it when done.

The two threads reconnect when labwc restarts; the others connect anew each time, so a labwc restart costs at most the call that was running. Output size changes go through `wlr-randr` as a child process, the way `xrandr.rs` calls `xrandr`, because the output management protocol needs a full configuration transaction and `wlr-randr` already does it.

### Screen capture shared by WebRTC and the agent
The capture loop runs only while a WebRTC viewer is connected, on a Wayland connection of its own that opens with the first viewer and closes after the last. It asks for frames with `copy_with_damage` at most 30 times a second, so an idle screen costs almost nothing. After each changed frame it copies two more frames without waiting for damage: a single frame after an idle period reached the browser in 30 ms but showed only when the next frame arrived, up to a second later. With the two extra frames a pointer move shows in the video 35 ms after the browser sent it (median of 10, localhost). An idle screen sends its last frame again every second. The agent's `screenshot` asks for one frame without damage tracking and does not need the loop.

### Encoding with ffmpeg
For video, `vncd` pipes raw frames into `ffmpeg -f rawvideo` and reads H.264 Annex B back: `libx264`, preset `ultrafast`, tune `zerolatency`, constrained baseline profile, a keyframe every 2 seconds. For sound, a second ffmpeg reads `-f pulse` from the monitor of the `vncd` null sink and writes Opus at 48 kHz in Ogg. Both run once, however many viewers there are, and stop when the last viewer leaves. A size change restarts the video encoder. So does a new viewer or a keyframe request from a browser, at most twice a second, so the first picture arrives at once. Video packets carry the `playout-delay` header extension set to 0, which asks the browser not to hold pictures in a jitter buffer.

Alternatives considered:
- GStreamer with `webrtcbin`: a complete WebRTC stack, but it needs a GLib main loop and a large plugin set in the image, and signaling would move out of `vncd`.
- PipeWire screencast through xdg-desktop-portal-wlr: the portal needs D-Bus activation and a permission dialog, and it gives the same frames as screencopy.

### WebRTC with str0m on one UDP socket
`str0m` is a sans-IO WebRTC library in pure Rust. `vncd` owns one UDP socket on `WEBRTC_PORT` (default 8443) and routes datagrams to peers by ICE credentials and source address, so every viewer shares that port and the deployment adds one `-p 8443:8443/udp`. `vncd` acts as ICE-lite with a single host candidate. Media is DTLS-SRTP, H.264 and Opus, send-only.

The candidate address is `WEBRTC_HOST` when set. Otherwise `vncd` takes the host of the signaling request: an IP literal as is, a name resolved with the system resolver. A browser that opened `http://localhost:6080` therefore gets `127.0.0.1:8443`, which Docker forwards. Behind a reverse proxy the Host header names the proxy, so the README tells users to set `WEBRTC_HOST` or publish the UDP port on that machine.

### Signaling
`GET /api/webrtc` upgrades to a WebSocket. The browser sends an SDP offer with receive-only video and audio, `vncd` answers. Trickle ICE is not needed because the server has one candidate and is ICE-lite. The endpoint sits behind `HTTP_PASSWORD` and `RELATIVE_URL_ROOT` and refuses requests whose `Sec-Fetch-Site` is `cross-site`. Only browsers that passed the signaling get the ICE credentials that the UDP socket accepts.

### Web client
`api/state` reports `webrtcAvailable`. When it is true, the client opens a peer connection and puts a `<video>` element over the noVNC canvas, which stays underneath to take input, as video mode does now. Sound starts muted because of autoplay rules; a button turns it on. If the connection is not up after 5 seconds, or drops, the client removes the video and the VNC picture shows. `?webrtc=0` turns WebRTC off for that page.

### PipeWire without systemd
`vncd` runs pipewire, wireplumber and pipewire-pulse as the desktop user with the session bus address in their environment. A drop-in under `/etc/pipewire/pipewire.conf.d/` creates a null sink named `vncd` and makes it the default, so applications play to it whether they use PulseAudio or PipeWire.

### Agent on Wayland
The `Agent` trait gets a Wayland implementation next to `xagent.rs`:
- `screenshot`: one screencopy frame, then the existing conversion, scaling and PNG code in `agent.rs`.
- `run_actions`: pointer actions through the virtual pointer in output coordinates. Keys and text through a virtual keyboard: the module builds an XKB keymap that contains every keysym the call needs, uploads it and presses the keys. This is what `wtype` does, and it avoids the borrowed keycode trick and its `MappingNotify` timing. Every keysym sits at level 1 of its own keycode, so capitals need no Shift. Named keys keep their usual evdev codes; characters take their US layout code when it is free, otherwise one of the 47 codes that type characters on a US layout. A call that needs more characters than that uploads a new keymap when it runs out. The devices last for the call.
- wlroots does not derive a virtual keyboard's modifier state from its keys, so `vncd` sends `modifiers` with every modifier key it presses or releases; without it `ctrl+l` types `l`.
- labwc's seat has no keyboard until the first keyboard device appears, and programs bind `wl_keyboard` only when the seat announces one. Keys sent in that gap are lost: in the first test the whole first line was. When the seat lacked the capability, `vncd` waits 200 ms after creating the device. The same holds for the pointer.
- `windows`: title, app ID and the active state from foreign-toplevel. The protocol does not expose position or size, so `x`, `y`, `width` and `height` are `null` on this flavor. The MCP tool description says so. Window IDs are positions in labwc's list, newest first, and change when windows open or close.

### Text from the browser's input method
`/api/type` receives text the user composed with the host's input method. It takes one of two paths:
- Input method: if the focused program has text input enabled, `vncd` sends the text with `commit_string` and waits until labwc answers a `wl_display.sync`, so keys typed after the request returns come after the text. No keys are simulated. foot and Chromium 156 enable text input without extra flags.
- Virtual keyboard: otherwise, and for text with control characters, the text goes through the same virtual keyboard as the agent's `type` action. Xwayland programs always take this path.

labwc stamps committed text with the program's text input serial as labwc last saw it, and foot drops text whose serial is older than its own. foot commits a new text input state each time its cursor moves, so text committed right after keys can be dropped while foot is still catching up. `vncd` therefore waits until 50 ms after the last `done` from labwc, at most 500 ms, before it commits.

`vncd` holds the seat's only input method. If another program holds it first, labwc says so and `/api/type` always uses the virtual keyboard.

`vncd` chooses the keycodes of the generated keymap itself and leaves out keycodes that programs treat as special keys. Chromium, on Wayland and on Xwayland alike, drops a CJK character whose keycode is evdev 1 (`KEY_ESC`), which is the first keycode `wtype` assigns; a Latin letter on that keycode is typed.

VNC keys and `/api/type` reach labwc through two clients, wayvnc and `vncd`, with no order between them. When composed text follows a VNC key by less than about 10 ms, the two can swap; at 50 ms they never did. `/websockify` runs through `vncd`, so `/api/type` waits until 50 ms after the last client-to-server bytes it forwarded on any VNC connection before it types. A person composing Chinese takes far longer than that between the last key and the committed text.

### Clipboard on Wayland
data-control replaces XFIXES and selections. Text from the desktop is read as `text/plain;charset=utf-8` and published on `api/clipboard`. Text from the browser makes `vncd` the selection owner for both the clipboard and the primary selection. The web client and the WebSocket protocol stay the same.

## Risks / Trade-offs

- [One base] Users who want the Wayland flavor on Debian or an older Ubuntu cannot get it → the X11 flavors stay available there; another base can be added once its labwc has the input method protocol.
- [wayvnc authentication] Users of `VNC_PASSWORD` must type a user name. Apple Remote Desktop security is weak (128-bit Diffie-Hellman, AES-128-ECB), about as weak as the VncAuth the X11 flavors use → the README keeps telling users to put HTTPS in front and not to expose port 5900.
- [CPU cost] Software H.264 at 1920x1080 and 30 fps takes about one core → the encoder runs only while someone watches, and damage-based capture skips idle frames.
- [UDP not reachable] Corporate networks often block UDP → the client falls back to the VNC picture after 5 seconds; TURN is a non-goal for now.
- [Wrong candidate address] Split DNS or NAT can make the Host header resolve to an address the browser cannot reach → `WEBRTC_HOST` overrides it, and the fallback keeps the desktop usable.
- [Text input race] The wait above shortens the window but cannot close it: foot can move its cursor after `vncd` committed. Under amd64 emulation on an arm64 Mac with a WebRTC viewer running, an agent typing on the virtual keyboard and then calling `/api/type` lost the `/api/type` text in 1 of 8 rounds (2 of 4 without the wait). On arm64 without emulation no text was lost in 15 rounds. A person composing text is far slower than these calls.
- [Binary size] str0m 0.26 with the `rust-crypto` feature adds about 2.9 MB to the static aarch64 binary; it needs neither OpenSSL nor a C compiler.

## Spike results

Measured on 2026-12-10 with throwaway containers on an arm64 Mac (Docker Desktop), ubuntu:24.04, ubuntu:26.04 and debian:13. The spike code is not part of this change.

| Check | 24.04 (labwc 0.7.1, wayvnc 0.7.2) | 26.04 (0.9.3, 0.9.1) | debian:13 (0.8.3, 0.9.1) |
|-------|------|------|------|
| labwc headless + pixman as uid 1000, no `--privileged`, no logind | works | works | works |
| screencopy, data-control, virtual pointer, virtual keyboard, foreign-toplevel, output management | all present | all present | all present |
| input-method-v2, text-input-v3 | missing | present | present |
| `wlr-randr --custom-mode` while a VNC client is connected | client gets ExtendedDesktopSize 1600x900 | same | same |
| PipeWire, WirePlumber, pipewire-pulse without systemd; `vncd` null sink default; `ffmpeg -f pulse` records its monitor | works | works | works |
| wayvnc `enable_auth` + `relax_encryption` | offers 129, 5, 30 | same; noVNC 1.7 connects with user name and password | same |

WebRTC (26.04 container, `-p 8443:8443/udp`, candidate 127.0.0.1): str0m 0.26 with `rust-crypto` builds as a static musl binary for aarch64 and x86_64. Chromium connects through ICE-lite, decodes ffmpeg `libx264` constrained baseline 1280x720 at 30 fps with about 10 ms in its jitter buffer, and a second tab on the same UDP port decodes at the same time.

Typing (VNC keys `ab`, composed `中文`, VNC keys `cd`, repeated):

| Program | Virtual keyboard (`wtype`) | Input method (`commit_string`) |
|---------|------------------|------------------|
| foot, debian:13 and 24.04 | correct | correct (debian:13) |
| Chromium on Wayland, debian:13 | drops `中` when it sits on the first keycode; correct otherwise | correct |
| Chromium on Xwayland, debian:13 | same as on Wayland | not offered: the program has no text input |

The two paths also swap order with VNC keys sent less than about 10 ms earlier, as described under the input method decision. xterm under Xwayland exited right after start in the spike container and was not tested.
