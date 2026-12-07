## Why

After the browser window changes size, the only way to fit the desktop to it is to open `/resize` or call `/api/reset?w=&h=` by hand (README, "Screen Resolution"). Users do not find either. A button in the noVNC control bar makes it one click.

A resize restarts the X group, so it is destructive. Measured on `ubuntu:24.04` + `xfce4`:

- `/api/reset` stops Xvfb, the desktop session and x11vnc and starts them again at the new size, in about one second.
- Every window the user opened closes: apps started from the panel share the session's process group and get SIGTERM; any other X client loses its display and exits. Unsaved work is lost.
- Processes without a window (for example `nohup` jobs started from a terminal) keep running.
- Extra programs from `/etc/supervisor/conf.d` are not in the X group. When they are X clients they exit with the display and the supervisor starts them again a second later, without their previous state.

So the button must warn before it resizes.

Resizing without a restart was checked and is not possible with the current stack: Xvfb 21.1 exposes RANDR with a single mode whose size is also the maximum, so `xrandr --fb`, `--newmode` and `--addmode` cannot change the screen size and x11vnc `-xrandr` has nothing to follow. That would need another X server (TigerVNC `Xvnc`, or Xorg with the dummy driver), which is out of scope.

## What Changes

- A "Fit desktop to window" icon button in the noVNC control bar, after the full screen button.
- Clicking it opens a confirm dialog in noVNC's dialog style that names the current and the new size and says that open windows will close. Cancel (or Escape) closes it without a request.
- Confirming sends `GET api/reset?w=W&h=H` with the size of the VNC view. noVNC reconnects by itself when x11vnc comes back; the page is not reloaded.
- With `RESOLUTION` set, the button is disabled and its tooltip says the size is fixed by `RESOLUTION`.
- README "Screen Resolution" describes the button and the warning.

No `vncd` change: the button uses the existing `/api/reset`.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-gateway`: adds the fit-to-window button of the web client.

## Impact

- Code: `frontend/static/vncd-hook.js` (button and dialog in noVNC), `frontend/static/app.js` (parent page sends the reset and tells noVNC whether the size is fixed), a new icon `frontend/static/vncd-resize.svg`.
- Docs: README "Screen Resolution".
