## Why

The image is built on Xvnc and an X11 desktop session, and that path is closing. GNOME 49 and later have no X11 session, so Ubuntu 26.04 already ships without a `gnome` image, and other desktops are moving the same way. Video mode has its own problems: it is a preview, works only on Linux hosts with `modprobe snd-aloop`, and streams FLV with H.264 and MP3 over HTTP, which adds seconds of delay.

Both problems sit on one pipeline. Under Wayland the screen comes from the compositor's capture protocol, and that capture can feed WebRTC directly. Building WebRTC on X11 first would mean building it twice. This change adds a Wayland desktop with WebRTC video and sound as one flavor, next to the X11 flavors.

## What Changes

- New flavor `FLAVOR=labwc` on Ubuntu 26.04: the labwc compositor on the wlroots headless backend, waybar as the panel, foot as the terminal, Chromium running natively on Wayland, Xwayland for X11 programs. The `xfce4` and `gnome` flavors stay as they are.
- WayVNC replaces Xvnc as the VNC server on port 5900 in this flavor, so noVNC, `/websockify` and every VNC client keep working.
- WebRTC streaming built into `vncd`: the screen is captured with wlr-screencopy, encoded to H.264 by ffmpeg, and sent with Opus sound from PipeWire over WebRTC. All peers share one UDP port (`WEBRTC_PORT`). The web client shows the WebRTC video over the noVNC canvas, as video mode does, and keyboard and mouse still go through VNC. When no WebRTC connection comes up, the client keeps the VNC picture.
- PipeWire, WirePlumber and pipewire-pulse run in the container as supervised programs; applications play sound to a null sink that WebRTC streams. No kernel module and no `/dev/snd` is needed.
- The existing features work in the new flavor through Wayland protocols:
  - clipboard sync through wlr-data-control;
  - live resize, the fit button and `RESOLUTION` through wlr-output-management;
  - the agent API through wlr-screencopy, the virtual pointer and virtual keyboard protocols, and wlr-foreign-toplevel for the window list;
  - typing with the browser's input method through `/api/type`.
- New tag `<release>-ubuntu-26.04-labwc` on amd64 and arm64. Building `FLAVOR=labwc` on another base fails with a message.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `image-build`: adds the `labwc` flavor, its packages and its published tags.
- `desktop-runtime`: adds the Wayland process set, PipeWire, and Wayland versions of the clipboard bridge, resize and agent.
- `web-gateway`: adds WebRTC signaling and media on a UDP port, and the web client's WebRTC view.

## Non-goals

- GNOME on Wayland (mutter headless with gnome-remote-desktop or the screencast portal). It is the next change and reuses the WebRTC part of this one.
- Input over a WebRTC data channel. VNC keeps carrying keyboard and mouse.
- WebRTC on the X11 flavors. Their video mode stays as it is.
- TURN, STUN or ICE over TCP. A browser that cannot reach the UDP port gets the VNC picture.
- Several screens, GPU rendering or hardware encoding.

## Impact

- Code: new Wayland modules in `vncd` for screen capture, input, window list, clipboard and output size, a WebRTC module with signaling and the shared UDP socket, a flavor switch in the process set, `WEBRTC_PORT` and `WEBRTC_HOST` in `vncd/src/config.rs`, the WebRTC view in `frontend/`.
- Dependencies: `wayland-client` and `wayland-protocols-wlr` (pure Rust with the `wayland-backend` Rust implementation) and `str0m` for WebRTC, so `vncd` stays a static musl binary.
- Image: the `labwc` flavor installs labwc, wayvnc, wlr-randr, waybar, foot, xwayland, pipewire, wireplumber, pipewire-pulse and ffmpeg. The X11 flavors do not change.
- Deployment: WebRTC needs one more published UDP port, for example `-p 8443:8443/udp`. Without it the flavor works as a VNC desktop.
- Docs: README section on the Wayland flavor and the UDP port; ARCHITECTURE for the Wayland process set and the WebRTC path.
- `/api/type`, which the browser input method bridge uses, types through the Wayland virtual keyboard in this flavor, and through the input method protocol where the focused program supports it. The web client does not change.
