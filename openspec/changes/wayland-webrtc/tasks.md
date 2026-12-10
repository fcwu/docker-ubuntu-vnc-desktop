## 1. Feasibility spike

- [x] 1.1 Build a throwaway `labwc` image on ubuntu:24.04, ubuntu:26.04 and debian:13; verify labwc starts headless with the pixman renderer as a non-root user without logind, and wayvnc on port 5900 shows it in noVNC
- [x] 1.2 List the globals labwc offers on each base (`wayland-info`); verify screencopy, data-control, virtual pointer, virtual keyboard, foreign-toplevel and output management are present, and record any that are missing in design.md
- [x] 1.3 Verify `wlr-randr --custom-mode` resizes the headless output while wayvnc stays connected and noVNC follows the new size
- [x] 1.4 Verify PipeWire, WirePlumber and pipewire-pulse run without systemd, the `vncd` null sink is the default, and `ffmpeg -f pulse` records its monitor
- [x] 1.5 Verify `str0m` builds for `x86_64` and `aarch64` musl without OpenSSL and sends a test H.264 stream from ffmpeg to Chromium over one UDP port; record the binary size increase
- [x] 1.6 Type through a virtual keyboard with a generated keymap (as `wtype`) and, where labwc offers it, through input-method-v2 `commit_string`; verify `ab` + `中文` + `cd` mixed with VNC keys in foot, Chromium and an Xwayland program, and record which path each program needs (xterm under Xwayland did not start in the spike container; Chromium on Xwayland was tested instead)

## 2. Image

- [x] 2.1 `FLAVOR=labwc` in `install-packages.sh` and the Dockerfile: packages, labwc `rc.xml`, `menu.xml` and `autostart`, waybar config, Chromium Wayland flag, PipeWire drop-in; verify the build on ubuntu:26.04, the error message on debian:13 and ubuntu:24.04, and the error message for an unknown flavor
- [x] 2.2 `VNCD_DESKTOP=labwc` selects the Wayland process set; verify unit tests for the process list and order

## 3. Runtime

- [x] 3.1 Wayland process set in the supervisor: session D-Bus, PipeWire group, labwc, wayvnc after the Wayland socket; `XDG_RUNTIME_DIR` owned by the desktop user; verify killing labwc restarts labwc and wayvnc
- [x] 3.2 wayvnc config from `VNC_PASSWORD` (user name, password, `relax_encryption`), `--disable-resizing`, initial size through `wlr-randr`; `XVNC_ARGS` warning; verify noVNC connects with and without a password and TigerVNC viewer connects with RSA-AES
- [x] 3.3 Wayland client thread in `vncd`: connect, bind the protocols, reconnect after labwc restarts; verify against a running labwc
- [x] 3.4 Resize through `wlr-randr` behind the same interface as `xrandr.rs`, with fallback restart; verify `/api/reset?w=1600&h=900` then `900x600` keeps an open terminal
- [x] 3.5 Clipboard through data-control behind the interface of `xclip.rs`; verify desktop → `/api/clipboard` and browser → `wl-paste` and `wl-paste --primary` with `複製 copy`

## 4. WebRTC

- [ ] 4.1 `WEBRTC_PORT` and `WEBRTC_HOST` config; candidate address from the Host header; verify unit tests for IP literals, names, ports and overrides
- [ ] 4.2 Shared UDP socket and peer routing with str0m, ICE-lite, send-only H.264 and Opus; verify unknown datagrams are dropped
- [ ] 4.3 Capture loop with screencopy damage, at most 30 fps, feeding one ffmpeg H.264 encoder; Opus encoder from the sink monitor; start with the first peer, stop after the last; restart the video encoder on size change; verify no ffmpeg remains 15 s after the last peer
- [ ] 4.4 `/api/webrtc` signaling WebSocket with auth, `RELATIVE_URL_ROOT`, `Sec-Fetch-Site` check and 404 on X11 flavors; `webrtcAvailable` in `api/state`; verify in-process tests
- [ ] 4.5 Web client: peer connection, video over the noVNC canvas, sound toggle, 5 s fallback to VNC, retry on reconnect, `?webrtc=0`; verify in Chromium, Firefox and Safari

## 5. Agent

- [ ] 5.1 Wayland `Agent` implementation: screenshot through screencopy, pointer through the virtual pointer, keys and text through a virtual keyboard with a generated keymap; verify typing `aA中文 hi!測` into foot and the keyboard layout of wayvnc input unchanged afterwards
- [ ] 5.2 `/api/type` on Wayland: input method when the focused program has text input, otherwise the virtual keyboard with keycodes that avoid special keys; wait 50 ms after the last forwarded VNC bytes; verify `中` first in Chromium on Wayland and on Xwayland, and verify the bridge with the macOS Cangjie input method typing mixed Chinese and English into foot and Chromium
- [ ] 5.3 Window list from foreign-toplevel with `null` geometry; MCP tool description notes it; verify with foot and Chromium open

## 6. CI, docs and checks

- [ ] 6.1 CI matrix: `labwc` on ubuntu:26.04 and two architectures, smoke test that waits for labwc and wayvnc and checks `/api/state`; publish `ubuntu-26.04-labwc`
- [ ] 6.2 README: Wayland flavor, UDP port, `WEBRTC_HOST` behind proxies, VNC user name prompt, window geometry limit; ARCHITECTURE: Wayland process set and WebRTC path
- [ ] 6.3 `make test` and `make lint` pass in `rust:1-alpine`; `openspec validate wayland-webrtc` passes
- [ ] 6.4 Verify in the built image (ubuntu:26.04, arm64 and amd64): WebRTC picture and sound in Chromium, delay of a window move under 300 ms, fallback with the UDP port unpublished, resize, clipboard both ways, agent API and MCP; screenshots for the README
