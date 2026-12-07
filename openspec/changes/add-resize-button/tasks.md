## 1. Investigation

- [x] 1.1 Measure what `/api/reset` restarts on `ubuntu:24.04` + `xfce4`: desktop apps, windowless processes, `conf.d` programs
- [x] 1.2 Check `xrandr` on Xvfb with RANDR and x11vnc `-xrandr` as a resize without restart

## 2. Web client

- [x] 2.1 Icon `frontend/static/vncd-resize.svg` in noVNC's control bar style
- [x] 2.2 `vncd-hook.js`: button after the full screen button, confirm dialog with Resize/Cancel/Escape, Cancel focused, strings through `_()`, disabled with tooltip when the size is fixed, hidden without a parent page
- [x] 2.3 `app.js`: handle `{"from":"novnc","action":"resize"}` with `api/reset` at the frame size without reloading the iframe; post `fixedResolution` to the iframe

## 3. Verification

- [x] 3.1 Chrome on a local `ubuntu:24.04` `xfce4` image: resize the window, Cancel once, then Resize; the desktop comes back at the new size without a page reload; screenshots of the button, the dialog and the result under `screenshots/`
- [x] 3.2 Chrome with `RESOLUTION=1280x720`: button disabled with the tooltip; hidden when `vnc.html` is opened directly
- [x] 3.3 `make test`, `make lint` and `openspec validate add-resize-button` pass

## 4. Docs

- [x] 4.1 README "Screen Resolution": the button, the warning, `/resize` and `/api/reset` kept
