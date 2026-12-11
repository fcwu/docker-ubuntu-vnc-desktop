## 1. Reconnect

- [x] 1.1 Load noVNC with `reconnect=0` in `app.js` and replace the 5-second reload with a reload when the frame has no hook for 5 seconds; verify by stopping vncd's web port briefly while the frame loads and seeing it load again
- [x] 1.2 Add the reconnect loop with 1, 2, 4, 5 s waits to `vncd-hook.js`, reset on connect; verify in Chrome by killing the VNC server and watching the attempts in the console

- [x] 1.3 Keep polling `/api/state` with the same waits while vncd is unreachable, without the "Service is unavailable" message; verify by stopping the container for 20 seconds and seeing the desktop return at the window size

## 2. noVNC screens and dock

- [x] 2.1 Hide noVNC's connect dialog, transition overlay, status popups and credentials dialog with CSS from the hook; verify in Chrome that none appears during an outage
- [x] 2.2 Show "Connecting..." / "Reconnecting..." with the failure reason as tooltip in the dock and remove "Disconnect"; verify in Chrome

## 3. Container verification

- [x] 3.1 In an `xfce4` container: kill Xvnc, and restart the container without a web password; the desktop comes back with no click and no noVNC screen. With a web password, a restart leads to the login page. Record the results in the PR
- [x] 3.2 In a `labwc` container: kill wayvnc; the desktop comes back with no click. Record the result in the PR
