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

labwc was chosen over sway (tiling, unfamiliar to desktop users) and over Wayfire or KDE (heavier, need GPU or logind). It is a stacking window manager with a root menu and window decorations, close to the Xfce flavor.

Alternative considered: Xwayland inside labwc and keep every X11 code path. It would keep the code, but it is still X11 for every protocol `vncd` uses and would not prove the Wayland path that GNOME needs next.

### Process set per flavor
The supervisor gets a second process group for `labwc`, in this order: the session D-Bus daemon, PipeWire, WirePlumber, pipewire-pulse, labwc, then wayvnc once the Wayland socket exists. Restart, backoff and shutdown rules stay as they are. `/api/reset` restarts only labwc and wayvnc when the live resize fails.

### WayVNC replaces Xvnc on port 5900
wayvnc attaches to labwc and listens on 127.0.0.1 and the container address, port 5900, so `/websockify` and outside VNC clients work unchanged. wayvnc does not offer VncAuth. When `VNC_PASSWORD` is set, `vncd` writes a wayvnc config with `enable_auth`, the desktop user's name and that password, and an RSA key for RSA-AES security, which noVNC 1.4 and later support. noVNC then asks for user name and password instead of password only. The README says so. VNC clients without RSA-AES need an SSH tunnel or no `VNC_PASSWORD`.

### One Wayland client in vncd
A new module keeps a `wayland-client` connection to labwc on its own thread, the way `xclip.rs` keeps an X connection. It binds:
- `zwlr_screencopy_manager_v1` for frames, into shared-memory buffers;
- `zwlr_data_control_manager_v1` for the clipboard;
- `zwlr_virtual_pointer_manager_v1` and `zwp_virtual_keyboard_manager_v1` for agent input;
- `zwlr_foreign_toplevel_manager_v1` for the window list.

The connection reconnects when labwc restarts. Output size changes go through `wlr-randr` as a child process, the way `xrandr.rs` calls `xrandr`, because the output management protocol needs a full configuration transaction and `wlr-randr` already does it.

### Screen capture shared by WebRTC and the agent
The capture loop runs only while a WebRTC viewer is connected. It asks for frames with `copy_with_damage` at most 30 times a second, so an idle screen costs almost nothing. The agent's `screenshot` asks for one frame without damage tracking and does not need the loop.

### Encoding with ffmpeg
For video, `vncd` pipes raw frames into `ffmpeg -f rawvideo` and reads H.264 Annex B back: `libx264`, preset `ultrafast`, tune `zerolatency`, constrained baseline profile, a keyframe every 2 seconds. For sound, a second ffmpeg reads `-f pulse` from the monitor of the `vncd` null sink and writes Opus at 48 kHz in Ogg. Both run once, however many viewers there are, and stop when the last viewer leaves. A size change restarts the video encoder. A new viewer waits for the next keyframe, at most 2 seconds.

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
- `run_actions`: pointer actions through the virtual pointer in output coordinates. Keys and text through a virtual keyboard: the module builds an XKB keymap that contains every keysym the call needs, uploads it, presses the keys and keeps it until the next call. This is what `wtype` does, and it avoids the borrowed keycode trick and its `MappingNotify` timing.
- `windows`: title, app ID and the active state from foreign-toplevel. The protocol does not expose position or size, so `x`, `y`, `width` and `height` are `null` on this flavor. The MCP tool description says so.

### Text from the browser's input method
`/api/type` receives text the user composed with the host's input method. In this flavor it goes through the same virtual keyboard as the agent's `type` action: a keymap with the needed keysyms is uploaded, the keys are pressed, and the keymap stays until the next call. Each switch between wayvnc's keyboard and this one sends the focused program a new keymap, so typing that alternates quickly between VNC keys and composed text is the case to test.

If labwc offers `zwp_input_method_manager_v2`, `vncd` also registers as an input method and sends the text with `commit_string` when the focused program has enabled text input (text-input-v3: foot, GTK, Chromium with `--enable-wayland-ime`). No keys are simulated on that path. Programs without text input, Xwayland programs among them, get the virtual keyboard. Task 1.6 measures both paths and decides whether the input method path is worth keeping.

### Clipboard on Wayland
data-control replaces XFIXES and selections. Text from the desktop is read as `text/plain;charset=utf-8` and published on `api/clipboard`. Text from the browser makes `vncd` the selection owner for both the clipboard and the primary selection. The web client and the WebSocket protocol stay the same.

## Risks / Trade-offs

- [labwc 0.7.1 on ubuntu:24.04] It may lack a protocol this design binds, data-control or output management in particular → task 1 checks each protocol on all three bases before anything else is built; a missing one is turned off on that base and noted in the README, or that base is dropped from the flavor.
- [wayvnc authentication] Users of `VNC_PASSWORD` must type a user name, and some native VNC clients do not speak RSA-AES → documented; the X11 flavors keep VncAuth.
- [CPU cost] Software H.264 at 1920x1080 and 30 fps takes about one core → the encoder runs only while someone watches, and damage-based capture skips idle frames.
- [UDP not reachable] Corporate networks often block UDP → the client falls back to the VNC picture after 5 seconds; TURN is a non-goal for now.
- [Wrong candidate address] Split DNS or NAT can make the Host header resolve to an address the browser cannot reach → `WEBRTC_HOST` overrides it, and the fallback keeps the desktop usable.
- [Binary size] str0m and its crypto add to the static binary → measured in task 3; OpenSSL is avoided in favour of a pure-Rust crypto backend if str0m offers one, so the musl build stays static.
