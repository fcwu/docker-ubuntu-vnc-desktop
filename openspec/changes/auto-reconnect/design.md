## Context

- noVNC runs in an iframe loaded with `reconnect=1&reconnect_delay=1000`. Its `disconnectFinished` shows an error popup, then either schedules `UI.reconnect` with the fixed delay or, when reconnecting is off, opens the control bar and the Connect dialog.
- `app.js` additionally reloads the iframe after 5 seconds of disconnection.
- `vncd-hook.js` polls the RFB state every 250 ms and posts it to the parent; `vncd-dock.js` already keeps the dock shown while not connected.
- Since `web-password-login`, the browser never needs a VNC password, and an ended session shows up as 401 on `/api/state`, which reloads the page into the login page.

## Goals / Non-Goals

**Goals:** no noVNC dialog ever on screen; reconnection with back-off owned by our code.

**Non-Goals:** replacing `vnc.html` with our own RFB client; giving up after some number of attempts.

## Decisions

### The hook owns reconnection
`app.js` loads noVNC with `reconnect=0`, so noVNC never schedules its own attempt and ends in its disconnected state (Connect dialog, hidden by CSS). The hook's poll sees `UI.rfb` undefined after a connection existed or an attempt ended, and calls `UI.connect()` after the next wait (1, 2, 4, then 5 s). The attempt counter resets when the state becomes `connected`.
- Alternative: keep noVNC's reconnect and change `reconnect_delay` between attempts. Rejected: noVNC reads the delay synchronously inside its disconnect handler, before our listeners run, so the first wait is always the old value.

### Hide noVNC's screens with CSS
The hook adds `display: none !important` for `#noVNC_connect_dlg`, `#noVNC_transition`, `#noVNC_status` and `#noVNC_credentials_dlg`. noVNC still writes its status text into `#noVNC_status`; the dock reads it as the failure reason for its tooltip.

### Frame reload only when the hook is missing
`app.js` drops the 5-second reload. Every second it checks whether the frame exposes the hook (`vncdScreenSize`); a frame that loaded an error page (vncd unreachable while loading) is cross-origin or lacks the hook. After 5 such checks in a row it loads the frame again.

### Disconnect goes away
With automatic reconnection a manual disconnect would reconnect at once. "Log out" is the way to leave.

## Risks / Trade-offs

- [The 401 reload races the hook's reconnect after a restart with a web password] → the WebSocket also gets 401 and fails; the hook keeps waiting with back-off while `/api/state` polling reloads the page within a second or two.
- [Hidden error text] → the reason stays reachable as the dock tooltip and in the browser console.
