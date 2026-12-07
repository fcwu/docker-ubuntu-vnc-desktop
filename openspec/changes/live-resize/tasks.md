## 1. vncd

- [x] 1.1 `programs.rs`: Xvnc replaces Xvfb and x11vnc in the X group (geometry, port, security types, `AcceptSetDesktopSize=0`, `XVNC_ARGS`); tests first
- [x] 1.2 `config.rs`: `XVNC_ARGS`; warn when `X11VNC_ARGS` is set; tests first
- [x] 1.3 `setup.rs`: write the VNC password file with DES in Rust; test against an `x11vnc -storepasswd` file
- [x] 1.4 `xrandr.rs`: parse `xrandr` output, build mode and set arguments; tests first
- [x] 1.5 `state.rs` / `web.rs`: `/api/reset?w=&h=` resizes live, checks and retries, falls back to a restart; drop the x11vnc video switch; tests first

## 2. Web client

- [x] 2.1 `app.js`: no noVNC reload after the first fit
- [x] 2.2 `vncd-hook.js`: the button resizes at once; remove the confirm dialog and its warning

## 3. Image

- [x] 3.1 `docker/install-packages.sh`: `tigervnc-standalone-server` instead of `xvfb` and `x11vnc`; fix the monitor-name note for Xfce

## 4. Verification

- [x] 4.1 `make test`, `make lint`, `openspec validate live-resize --strict`
- [x] 4.2 Build `ubuntu:24.04` `xfce4` and `debian:13` `gnome`; in Chrome: windows stay after the first fit, the button, `/resize` and `/api/reset`; panel or dock follow; screenshots under `screenshots/`
- [x] 4.3 `VNC_PASSWORD` works (noVNC prompts and connects with it); `RESOLUTION` disables the button; `X11VNC_ARGS` warning

## 5. Docs

- [x] 5.1 README: environment table (`XVNC_ARGS`, `X11VNC_ARGS`), "Screen Resolution" without the restart warning; ARCHITECTURE.md
