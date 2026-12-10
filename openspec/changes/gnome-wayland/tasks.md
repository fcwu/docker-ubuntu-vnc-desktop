## 1. Spikes

Each spike runs in an `ubuntu:26.04` container with GNOME Shell started as in design.md, and records its result in design.md before the tasks that depend on it start.

- [x] 1.1 List the `gsd-*` daemons the desktop needs: start GNOME Shell with none, then add them until Xwayland programs get the Yaru theme and fonts, the keyboard layout and media keys work, and the log shows no missing-service errors; record the list in design.md
- [x] 1.2 Read the ScreenCast stream of the virtual monitor with a prototype `vncd-capture` against libpipewire and with `gst-launch-1.0 pipewiresrc`; record frame rate at 1280x800, CPU use, whether damage rectangles and the embedded cursor arrive, and choose one in design.md
- [x] 1.3 Resize the running virtual monitor from 1024x768 to 1600x900 by stream renegotiation and by `ApplyMonitorsConfig`; record which keeps a terminal window and the dock, or that neither does, and update the GNOME resize scenario in the spec if live resize is not possible
- [x] 1.4 Type `中文輸入` into gnome-terminal, Text Editor and Chromium with `NotifyKeyboardKeysym` and Unicode keysyms, and with a prototype extension that commits through the shell's input method; record which programs show the text with each and choose the `/api/type` path
- [x] 1.5 Call `org.gnome.Shell.Introspect.GetWindows` as a plain session bus client; record which setting allows it, or decide on the extension
- [x] 1.6 Record Xwayland's display name when GNOME Shell starts it on demand, and how `vncd` learns it for extra programs
- [x] 1.7 Measure idle memory with all packages, then with localsearch, evolution-data-server and goa-daemon removed or not activatable; record both and check the dock, desktop icons and Files still work

## 2. Image

- [x] 2.1 Take the Wayland branch for `FLAVOR=gnome` on Ubuntu 26.04 and later in `docker/install-packages.sh`: GNOME Shell with the Ubuntu session, dock and desktop icons extensions, Yaru, gnome-terminal, Files, Xwayland, PipeWire, WirePlumber, pipewire-pulse, ffmpeg, no X11 packages; verify `which gnome-shell Xwayland ffmpeg Xvnc wayvnc` in the built image matches the spec
- [x] 2.2 Fail `FLAVOR=gnome` on bases other than `ubuntu:24.04`, `ubuntu:26.04` and `debian:13` with a message naming them; verify with `BASE_IMAGE=ubuntu:22.04`
- [x] 2.3 Add the gschema overrides for one workspace, dock favorites, lock screen and idle blank off on Wayland; verify with `gsettings get` as the desktop user
- [x] 2.4 Drop or deactivate the background services chosen in 1.7; verify idle memory against the number recorded there
- [x] 2.5 Install `gstreamer1.0-tools` and `gstreamer1.0-pipewire` for the capture path from 1.2; verify the image builds for amd64 and arm64 and `gst-inspect-1.0 pipewiresrc` finds the element
- [x] 2.6 Ship the `vncd@fcwu.github.io` extension with `CommitText` and `GetWindows`, enabled by default; verify `gnome-extensions list --enabled` shows it
- [x] 2.7 Record `VNCD_DESKTOP=gnome-wayland` for this branch and install the D-Bus policy that lets root own `org.freedesktop.login1`

## 3. Process set

- [x] 3.1 Add `Desktop::GnomeWayland` to `vncd/src/config.rs` as a Wayland desktop; verify with unit tests for parsing and `is_wayland`
- [x] 3.2 Add the process set in `vncd/src/programs.rs`: system D-Bus, session D-Bus, PipeWire, WirePlumber, pipewire-pulse, GNOME Shell headless with the Ubuntu session mode, the daemons from 1.1; verify with a unit test of the specs and by `pgrep` in the built image
- [x] 3.3 Implement the logind stand-in with `zbus` on the system bus; verify with a unit test of the method answers and by a GNOME Shell start without login1 errors in the log
- [x] 3.4 Give extra programs the Wayland session environment and Xwayland's display from 1.6; verify the unit test and the `gnome-terminal` scenario in the spec

## 4. Mutter session

- [x] 4.1 Open a RemoteDesktop session with a linked ScreenCast session of the virtual monitor over `zbus`, check RemoteDesktop `Version` is at least 1 and ScreenCast at least 4, and reopen both when GNOME Shell restarts; verify by killing `gnome-shell` and seeing the stream come back in the log
- [x] 4.2 Read frames from `gst-launch-1.0 pipewiresrc` into a source that keeps the latest frame and the tiles that changed; restart the pipeline with new caps to resize; verify a unit test of the tile compare and a frame count while a window moves
- [x] 4.3 Pass keysyms, absolute pointer motion, buttons and scroll to RemoteDesktop; verify typing and clicking in a terminal through a test client
- [x] 4.4 Sync the clipboard through RemoteDesktop with `/api/clipboard`; verify both clipboard scenarios for GNOME in the spec

## 5. VNC server

- [x] 5.1 Serve RFB 3.8 handshake, security None and VNC authentication, ServerInit and SetEncodings; verify with unit tests against recorded client bytes, including a wrong password
- [x] 5.2 Send Raw and ZRLE updates for changed 64x64 tiles; verify with a unit test that decodes ZRLE back to the frame, and that an idle screen sends no data for 10 seconds
- [x] 5.3 Announce size changes with DesktopSize and ExtendedDesktopSize, refuse client SetDesktopSize; verify with a test client and a resize
- [x] 5.4 Map key, pointer and cut text messages, plus Extended Clipboard, to the Mutter session; verify noVNC typing, a window drag in TigerVNC `vncviewer`, and UTF-8 clipboard in noVNC
- [x] 5.5 Accept several clients at once; verify two noVNC tabs and one `vncviewer` see the same desktop

## 6. WebRTC and gateway

- [x] 6.1 Feed the WebRTC encoder from the frame ring on GNOME; verify a picture in Chromium and a window move under 300 ms
- [x] 6.2 Report `webrtcAvailable` and answer 503 on `/api/live.flv` for GNOME on Wayland; verify with the existing state and live.flv tests extended to the new desktop

## 7. Agent and text input

- [x] 7.1 Screenshots from the ring and pointer and key actions through the Mutter session; verify `/api/screenshot` and `/api/input` against a running container
- [x] 7.2 `/api/type` through the path from 1.4, after the 50 ms VNC quiet time; verify the Chinese scenarios in Chromium and gnome-terminal and the mixed VNC keys scenario
- [x] 7.3 `/api/windows` and MCP `list_windows` through Introspect or the extension; verify the window list scenario with geometry
- [x] 7.4 Live resize through the path from 1.3 for `/api/reset`, the fit button and `RESOLUTION`; verify the GNOME resize scenario, or the restart fallback if 1.3 found no live path

## 8. CI and docs

- [x] 8.1 Add `gnome` on `ubuntu:26.04` for amd64 and arm64 to the CI matrix without a video variant, with a smoke test: `gnome-shell` runs, no Xvnc, `webrtcAvailable:true`, live.flv 503, default sink `vncd`, a VNC handshake on 5900, and a clean stop; verify with actionlint and the smoke script run locally against the image
- [x] 8.2 Update README: the `ubuntu-26.04-gnome` tag, GNOME on Wayland next to labwc with the UDP port and measured memory, and remove the line that 26.04 has no `gnome` tag; update ARCHITECTURE with the process set, the logind stand-in, the capture path and the VNC server; add a screenshot

## 9. Verification

- [ ] 9.1 Verify in the built image on arm64 and amd64: Ubuntu desktop with dock, WebRTC picture and sound, fallback to VNC with the UDP port unpublished, VNC password, resize, clipboard both ways, `/api/type` with Chinese, agent API and MCP, GNOME Shell restart; run `make test`, `make lint` and `openspec validate gnome-wayland --strict`
