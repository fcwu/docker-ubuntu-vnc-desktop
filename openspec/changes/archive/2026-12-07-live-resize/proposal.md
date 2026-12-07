## Why

Fitting the desktop to the browser window restarts Xvfb, the desktop session and x11vnc, so every open window closes and unsaved work is lost (issue #215). The fit-to-window button can only warn about it.

Xvfb cannot change its screen size: Xvfb 21.1 exposes RANDR with one mode whose size is also the maximum, and `xrandr --fb`, `--newmode` and `--addmode` fail, also when Xvfb starts with a large screen. A prototype on `ubuntu:24.04` replaced the X server and measured live resizes on `xfce4` and `gnome`:

- TigerVNC `Xvnc` (X server and VNC server in one process) changes size through RANDR in about 15 ms. Windows stay, the Xfce panel and the GNOME top bar and dock follow the new size, and noVNC gets the new size over the same connection (ExtendedDesktopSize), growing and shrinking. 200 resizes in a row kept the memory of Xvnc flat.
- Its memory at 1024x768 is the same as Xvfb's (65 MB vs 63 MB). Xorg with the dummy driver also works but uses more memory and still needs x11vnc.
- GNOME's mutter sometimes puts the screen back to the output's preferred mode right after an outside RANDR change. A mode set with `--output --mode` (without `--fb`) and a check-and-retry handles it; setting `--fb` in the same call made mutter turn the output off.

## What Changes

- **BREAKING** TigerVNC `Xvnc` replaces Xvfb and x11vnc: one program serves display `:1` and VNC on port 5900. `X11VNC_ARGS` is ignored with a warning at startup; the new `XVNC_ARGS` is appended to the Xvnc command line.
- `GET /api/reset?w=W&h=H` resizes the running X screen through RANDR instead of restarting. The desktop session, its windows and the VNC connection stay. If the live resize fails, `vncd` falls back to restarting the X group at the new size. Without `w` and `h`, `/api/reset` still restarts the X group at the current size.
- The web client no longer reloads noVNC after its first fit, and the fit-to-window button resizes at once, without the confirm dialog and its warning.
- `vncd` writes the VNC password file itself (the classic VNC DES format) instead of calling `x11vnc -storepasswd`.
- `/api/state?video=true` no longer turns off framebuffer updates: Xvnc has no such switch. The parameter is accepted and ignored.
- Images install `tigervnc-standalone-server` instead of `xvfb` and `x11vnc`.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `desktop-runtime`: the supervised process set (Xvnc instead of Xvfb and x11vnc), VNC options (`XVNC_ARGS`, `X11VNC_ARGS` ignored), screen resolution and GNOME resize without a restart.
- `web-gateway`: VNC bridge target, state API video switch, resize API, fit-to-window button.
- `image-build`: bundled software.

## Impact

- Code: `vncd/src/programs.rs`, `config.rs`, `setup.rs`, `state.rs`, `web.rs`, a new `vncd/src/xrandr.rs`; `frontend/static/app.js`, `frontend/static/vncd-hook.js`; `docker/install-packages.sh`.
- Users who set `X11VNC_ARGS` must move to `XVNC_ARGS` with Xvnc options.
- Docs: README (environment table, screen resolution), ARCHITECTURE.md.
