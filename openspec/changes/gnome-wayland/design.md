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
GNOME 50's gnome-session starts the shell through systemd user units, which the container does not have. `vncd` starts `gnome-shell --headless --wayland` directly as the desktop user, with `XDG_SESSION_TYPE=wayland`, `XDG_CURRENT_DESKTOP=ubuntu:GNOME` and `GNOME_SHELL_SESSION_MODE=ubuntu`, inside the session bus it already runs for PipeWire. The settings daemons `gsd-xsettings`, `gsd-keyboard`, `gsd-media-keys`, `gsd-a11y-settings`, `gsd-sound` and `gsd-housekeeping` run as supervised programs. `gsd-xsettings` needs `DISPLAY` and `XAUTHORITY` of the shell's Xwayland and is started once Xwayland is up. Every daemon logs once that `org.gnome.SessionManager` is missing and then works. Alternative: run gnome-session with a fake systemd user manager. Rejected: much more surface to fake than logind.

### logind stand-in in `vncd`
`vncd` owns `org.freedesktop.login1` on the system bus with `zbus` (pure Rust, tokio). It answers capability queries with `na`, `Inhibit` with the read end of a pipe it keeps open, and session and user lookups with one session object for the desktop user. A D-Bus policy file under `/etc/dbus-1/system.d/` lets root own the name. Alternative: a Python script. Rejected: the image has no Python and must not gain it.

### Screen from Mutter's ScreenCast through GStreamer
`vncd` opens a RemoteDesktop session and a ScreenCast session tied to it over `zbus` and records a virtual monitor (`RecordVirtual` with `cursor-mode` embedded and `is-platform` true). It reads the PipeWire node with `gst-launch-1.0 -q pipewiresrc target-object=<serial> always-copy=true ! video/x-raw,format=BGRx,width=W,height=H ! fdsink fd=1` as a child process, so every `W*H*4` bytes on the pipe are one frame. The caps set the size of the virtual monitor: a new size is a new `gst-launch-1.0` with new caps on the same node. `vncd` finds changed areas itself by comparing 64x64 tiles with the previous frame. `target-object` matches the node's object serial, which `vncd` reads with `pw-cli info <node>`: PipeWire reuses node IDs, so after GNOME Shell restarts the ID from `PipeWireStreamAdded` and the serial differ.

The virtual monitor takes pointer events only while a consumer reads the stream, so the capture runs for as long as the session does, with or without viewers. WirePlumber must run, or the stream stays paused.

Alternative: `vncd-capture`, a helper in a glibc build stage against libpipewire that passes Mutter's damage rectangles. Rejected after the spike: the GStreamer pipeline already delivers the frame rate the encoder uses, and a tile compare of a 1280x800 frame is a few milliseconds. Alternative: the PipeWire protocol in Rust. Rejected: large and unmaintained upstream.

### One frame source for VNC, WebRTC and screenshots
`webrtc/capture.rs` grows a source abstraction with two implementations: wlr-screencopy for labwc and the GStreamer pipe for GNOME. The GNOME source keeps the latest frame, so the VNC server, the WebRTC encoder and `/api/screenshot` read it without each opening their own stream.

### VNC server in `vncd`
A new `rfb` module serves RFB 3.8 on port 5900: security None or VNC authentication (the `des` crate is already a dependency), encodings Raw and ZRLE (zlib from `flate2` with the pure-Rust backend), and the DesktopSize, ExtendedDesktopSize and Extended Clipboard pseudo-encodings. It answers update requests with the tiles that changed since the client's last update, so an idle screen sends nothing. Key events go to `NotifyKeyboardKeysym`, pointer events to `NotifyPointerMotionAbsolute`, `NotifyPointerButton` and `NotifyPointerAxisDiscrete`. `/websockify` keeps bridging to 127.0.0.1:5900. Alternative: build gnome-remote-desktop with its VNC backend. Rejected: a source build of a GNOME component tied to Mutter's version, in an image that otherwise uses archive packages.

### GNOME Shell extension `vncd@fcwu.github.io`
The image ships one extension, enabled by default and pinned to the shell version in `metadata.json`. It owns `io.github.fcwu.Vncd` on the session bus with two methods:
- `CommitText(s)` passes the text to `Main.inputMethod.commit`, which sends it through text-input-v3 to the focused program.
- `GetWindows()` returns title, app ID, focus and frame rectangle of each normal window.

`/api/type` sends characters the keyboard layout has as keysyms through `NotifyKeyboardKeysym`, and every run of other characters through `CommitText`. Mutter handles keys on its input thread and the commit on the main thread, so `vncd` waits 50 ms after keys before a commit to keep the order. Mutter also drops the first keys of a session while it sets up its virtual keyboard; `vncd` presses Shift once when the session starts.

The extension also hides GNOME Shell's screen sharing indicator, which would show for `vncd`'s own screen cast all the time and whose stop button would end it. Unicode keysyms through RemoteDesktop do not work: Mutter logs `No keycode found for keyval` and drops them.

`org.gnome.Shell.Introspect.GetWindows` stays closed: GNOME Shell 50 allows it only to callers that own the GTK or GNOME portal backend's bus name, or in unsafe mode, and has no setting for it.

### Screen size
Resizing restarts the capture pipeline with the new size in its caps. The virtual monitor follows within a frame, and open windows and the dock stay.

### Trimmed session
Lock screen and idle blank are off through a gschema override (`org.gnome.desktop.screensaver lock-enabled`, `org.gnome.desktop.session idle-delay`, `org.gnome.desktop.lockdown disable-lock-screen`). The build removes the D-Bus activation files of services a container does not need: localsearch and Tracker miners, goa-daemon and the identity service, the gvfs volume monitors, GeoClue and UDisks. The snap extensions of the Ubuntu session mode are removed, as there is no snapd. evolution-data-server is not installed. Files, the dock and the desktop icons work without them. Idle memory of the container fell from 761 MiB to 569 MiB in the spike; the README states the number measured on the built image.

## Risks / Trade-offs

- [Mutter's D-Bus API changes between GNOME releases] → `vncd` checks the `Version` properties at start (RemoteDesktop 1, ScreenCast 4 in GNOME 50) and logs a clear error when either is lower; CI runs the smoke test on every build.
- [GNOME Shell crash ends every Wayland client] → Programs restart only if they are supervised; the spec promises the shell comes back, not the windows.
- [`gst-launch-1.0` is a tool, and its output format is the caps string] → `vncd` passes explicit caps and checks the byte count per frame; the smoke test reads a frame.
- [No consumer, no pointer] → The capture runs whenever GNOME Shell runs, so input works with no viewer connected.
- [Memory] → GNOME stays the heavy flavor; labwc is the light Wayland choice and the README says so.
- [The extension depends on GNOME Shell internals] → The extension is small, pinned to the shell version in `metadata.json`, and checked by the smoke test.

## Migration Plan

Archive `wayland-webrtc` first; these deltas assume its requirements are in the main specs. The `ubuntu:26.04` `gnome` tag is new, so no user migrates. Rollback is removing the matrix entry.

## Spike results

Run on 2026-12-11 in `ubuntu:26.04` on arm64 (Docker Desktop on macOS) with GNOME Shell 50.1, Mutter ScreenCast version 4.

| Question | Result |
|---|---|
| Settings daemons | All six listed above start and stay up. `gsd-xsettings` exits with "Authorization required" until it gets Xwayland's `XAUTHORITY`. |
| Capture | `pipewiresrc` gives BGRx at 1280x800, about 19 frames per second while the pointer moves, at 3% CPU for `gst-launch-1.0`. The pointer is drawn into the frame. No damage rectangles reach the pipe. |
| Resize | New caps on the same node took the monitor from 1024x768 to 1600x900 and 900x600 with a terminal window and the dock in place. `ApplyMonitorsConfig` was not needed. |
| Text | Unicode keysyms are dropped. `Main.inputMethod.commit` typed `中文輸入` into gnome-terminal and Text Editor, after ASCII typed with keysyms. Chromium is not in the spike container; task 7.2 checks it. |
| Window list | `GetWindows` answers `AccessDenied` to a plain client. |
| Xwayland | GNOME Shell starts Xwayland at start-up as `Xwayland :N -rootless … -auth $XDG_RUNTIME_DIR/.mutter-Xwaylandauth.XXXXXX`. `vncd` reads the display and the auth file from that command line in `/proc`. |
| Memory | 761 MiB idle with every package, 569 MiB with the services above not activatable. |
