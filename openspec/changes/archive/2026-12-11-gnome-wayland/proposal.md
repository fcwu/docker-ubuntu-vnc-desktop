## Why

Ubuntu 26.04 ships GNOME 50, which has no X11 session, so the image has no `gnome` tag on Ubuntu's newest release and no way to show the real Ubuntu Desktop there. A spike showed that GNOME Shell 50.1 runs in a container as a headless Wayland compositor with the Ubuntu session, its dock and desktop icons, without a GPU, once a stand-in answers its logind calls. The `wayland-webrtc` change built WebRTC video and sound for Wayland; this change puts GNOME on that path.

## What Changes

- `FLAVOR=gnome` on `ubuntu:26.04` builds GNOME Shell as a headless Wayland compositor with the Ubuntu session and Ubuntu's default look, instead of failing. `gnome` on `ubuntu:24.04` and `debian:13` stays on X11 as it is.
- `vncd` serves VNC itself on port 5900 in this flavor: frames come from Mutter's screen cast, keyboard and mouse go in through Mutter's remote desktop interface. noVNC, `/websockify` and other VNC clients keep working, and VNC stays the fallback when the WebRTC UDP port is unreachable.
- WebRTC video and Opus sound from the `labwc` flavor work the same way here, fed by the same screen cast.
- PipeWire, WirePlumber and pipewire-pulse run as in `labwc`.
- `vncd` answers GNOME Shell's calls to logind on the system bus, because the container has no systemd.
- Clipboard sync, live resize with the fit button and `RESOLUTION`, `/api/type` and the agent API (screenshot, input, window list, MCP) work through Mutter and GNOME Shell D-Bus interfaces.
- New tag `<release>-ubuntu-26.04-gnome` on amd64 and arm64, without a `-video` variant.
- Docs: README and ARCHITECTURE describe GNOME on Wayland; the line that Ubuntu 26.04 has no `gnome` tag goes away.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `image-build`: `gnome` builds on `ubuntu:26.04` as a Wayland flavor, with its packages and published tag.
- `desktop-runtime`: the GNOME Wayland process set, the logind stand-in, VNC served by `vncd`, and GNOME versions of clipboard, resize, text input and the agent.
- `web-gateway`: WebRTC, the state flags and the video mode rules cover both Wayland flavors.

## Non-goals

- GNOME on X11 for Ubuntu 26.04. GNOME 50 has none.
- RDP. Ubuntu's gnome-remote-desktop only offers RDP; the image keeps VNC and WebRTC.
- systemd in the container. Only the logind calls GNOME Shell makes at startup and at runtime are answered.
- Screen lock, suspend, power-off and user switching.
- Several monitors, GPU rendering, hardware encoding.

## Impact

- Depends on `wayland-webrtc`, which is not archived yet. The deltas here are written against the specs as they will be after `wayland-webrtc` is archived, so that change is archived first.
- Code: an RFB server and a Mutter screen cast and remote desktop client in `vncd`, a logind stand-in, a GNOME process set in `vncd/src/programs.rs`, GNOME backends for clipboard, resize, text input and the agent, and the WebRTC capture fed from the screen cast. A pure-Rust D-Bus crate keeps `vncd` a static musl binary.
- Image: the `ubuntu:26.04` `gnome` image installs GNOME Shell with the Ubuntu session, PipeWire, a program that reads PipeWire video for `vncd`, and ffmpeg; it drops the X11 packages and some background services GNOME pulls in.
- CI: the `gnome` matrix gains `ubuntu:26.04` on amd64 and arm64, with the Wayland smoke test.
- Deployment: like `labwc`, WebRTC needs a published UDP port; without it the flavor works as a VNC desktop.
