## Context

`wayland-webrtc` gave `vncd` a Wayland side for labwc: wayvnc serves VNC, and `vncd` uses wlroots protocols for capture (wlr-screencopy), input (virtual pointer and keyboard), clipboard (data-control), window list (foreign-toplevel), output size (output-management) and text (input-method-v2). Mutter implements none of these. Its equivalents are D-Bus interfaces on the session bus: `org.gnome.Mutter.ScreenCast` (version 4 in GNOME 50) delivers the screen as a PipeWire stream, and `org.gnome.Mutter.RemoteDesktop` injects keyboard and pointer events and carries the clipboard.

The spike on 2026-12-10 ran GNOME Shell 50.1 from the `ubuntu:26.04` archive as `gnome-shell --headless --wayland --virtual-monitor 1280x800` with `GNOME_SHELL_SESSION_MODE=ubuntu`, under `dbus-run-session`, with a system D-Bus daemon. It crashed at start until something owned `org.freedesktop.login1`; with a 40-line stand-in it reached the Ubuntu desktop with the dock and desktop icons, rendered without a GPU. The calls seen were `CanRebootToBootLoaderMenu`, two `Inhibit` for `sleep` and `GetUser`. The container used about 1 GB with tracker, evolution, goa and gvfs monitors started on demand. Ubuntu's gnome-remote-desktop is built with RDP only.

`vncd` is a static musl binary (`rust:1-alpine` build stage), so it cannot link libpipewire.

## Goals / Non-Goals

**Goals:**
- One screen source in `vncd` for GNOME that feeds the VNC server, WebRTC and the agent's screenshots.
- Reuse the WebRTC encoder, signaling, sound and web client from `wayland-webrtc` unchanged.
- Keep `vncd` a static musl binary.

**Non-Goals:**
- gnome-session and the systemd user units it now relies on.
- The screencast portal: it asks the user for consent and is meant for sandboxed applications.

## Decisions

### Flavor switch by release
`FLAVOR=gnome` stays one name. `install-packages.sh` takes the Wayland branch on Ubuntu 26.04 and later, and records `VNCD_DESKTOP=gnome-wayland` in the image; `Desktop::GnomeWayland` in `vncd` is a Wayland desktop. The tag stays `<release>-ubuntu-26.04-gnome`, which users would guess.

### GNOME Shell without gnome-session
GNOME 50's gnome-session starts the shell through systemd user units, which the container does not have. `vncd` starts `gnome-shell --headless --wayland` directly as the desktop user, with `XDG_SESSION_TYPE=wayland`, `XDG_CURRENT_DESKTOP=ubuntu:GNOME` and `GNOME_SHELL_SESSION_MODE=ubuntu`, inside the session bus it already runs for PipeWire. The settings daemons the desktop needs (at least `gsd-xsettings` for Xwayland programs, `gsd-keyboard` and `gsd-media-keys`) run as supervised programs; the spike task settles the list. Alternative: run gnome-session with a fake systemd user manager. Rejected: much more surface to fake than logind.

### logind stand-in in `vncd`
`vncd` owns `org.freedesktop.login1` on the system bus with `zbus` (pure Rust, tokio). It answers capability queries with `na`, `Inhibit` with the read end of a pipe it keeps open, and session and user lookups with one session object for the desktop user. A D-Bus policy file under `/etc/dbus-1/system.d/` lets root own the name. Alternative: a Python script. Rejected: the image has no Python and must not gain it.

### Screen from Mutter's ScreenCast through a capture helper
`vncd` opens a RemoteDesktop session and a ScreenCast session tied to it over `zbus`, and records the virtual monitor. The PipeWire stream is read by `vncd-capture`, a small helper built in a glibc stage on the same base image against libpipewire. It negotiates BGRx in shared memory with cursor drawn into the picture, and writes each frame with its damage rectangles into a shared-memory ring that `vncd` maps, with a short message per frame on a Unix socket. Renegotiation for a new size happens in the helper without restarting it.

Alternative: `gst-launch-1.0 pipewiresrc` writing raw frames to a pipe. It needs no new code but loses damage rectangles and cannot follow a size change without restarting the stream; it stays the fallback if the helper fails the spike. Alternative: the PipeWire protocol in Rust. Rejected: large and unmaintained upstream.

### One frame source for VNC, WebRTC and screenshots
`webrtc/capture.rs` grows a source abstraction with two implementations: wlr-screencopy for labwc and the helper's ring for GNOME. The ring keeps the latest frame, so the VNC server, the WebRTC encoder and `/api/screenshot` read it without each opening their own stream.

### VNC server in `vncd`
A new `rfb` module serves RFB 3.8 on port 5900: security None or VNC authentication (the `des` crate is already a dependency), encodings Raw and ZRLE (zlib from `flate2` with the pure-Rust backend), and the DesktopSize, ExtendedDesktopSize and Extended Clipboard pseudo-encodings. It answers update requests from the damage the helper reports, split into 64x64 tiles, so an idle screen sends nothing. Key events go to `NotifyKeyboardKeysym`, pointer events to `NotifyPointerMotionAbsolute`, `NotifyPointerButton` and `NotifyPointerAxisDiscrete`. `/websockify` keeps bridging to 127.0.0.1:5900. Alternative: build gnome-remote-desktop with its VNC backend. Rejected: a source build of a GNOME component tied to Mutter's version, in an image that otherwise uses archive packages.

### Text for `/api/type`
Two candidates, decided by the spike:
1. `NotifyKeyboardKeysym` with Unicode keysyms. Works only if Mutter finds or reserves a keycode for a keysym outside the current layout.
2. A GNOME Shell extension shipped in the image that exposes `CommitText(s)` on the session bus and passes the text to the shell's input method, which commits it through text-input-v3 to the focused program. Programs without text input get candidate 1 or the keysyms of the layout.

The same extension is the place for the window list if Introspect is closed (below).

### Window list
`org.gnome.Shell.Introspect.GetWindows` returns title, app ID, focus and frame rectangle. GNOME Shell limits it to allowed callers. The spike checks the setting that opens it; if none fits, the extension from the previous decision exposes the same data.

### Screen size
Resizing changes the virtual monitor. The spike tries, in order: renegotiating the ScreenCast stream to the new size (what gnome-remote-desktop does for RDP resize), and `org.gnome.Mutter.DisplayConfig.ApplyMonitorsConfig` on the virtual monitor. If neither keeps windows, the runtime restarts the display group as the existing requirement allows, and the spec scenario for live resize on GNOME is dropped before implementation.

### Trimmed session
Lock screen and idle blank are off through a gschema override (`org.gnome.desktop.screensaver lock-enabled`, `org.gnome.desktop.session idle-delay`, `org.gnome.desktop.lockdown disable-lock-screen`). Background services that a container does not need, such as localsearch, evolution-data-server and goa-daemon, are left out of the install or have their D-Bus activation files removed. The README states the idle memory measured afterwards.

## Risks / Trade-offs

- [Mutter's D-Bus API changes between GNOME releases] → `vncd` checks the `Version` property at start and logs a clear error when it is below 4; CI runs the smoke test on every build.
- [GNOME Shell crash ends every Wayland client] → Programs restart only if they are supervised; the spec promises the shell comes back, not the windows.
- [The capture helper ties the image to libpipewire's ABI] → It is built in the same `docker build` from the same base image, so they always match.
- [Memory] → GNOME stays the heavy flavor; labwc is the light Wayland choice and the README says so.
- [Text input candidate 2 depends on GNOME Shell internals] → The extension is small, pinned to the shell version in `metadata.json`, and checked by the smoke test.

## Migration Plan

Archive `wayland-webrtc` first; these deltas assume its requirements are in the main specs. The `ubuntu:26.04` `gnome` tag is new, so no user migrates. Rollback is removing the matrix entry.

## Open Questions

- Which `gsd-*` daemons the desktop needs. The spike task answers it without changing the specs.
