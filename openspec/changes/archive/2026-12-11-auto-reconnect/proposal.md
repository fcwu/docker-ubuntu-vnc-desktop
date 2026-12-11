## Why

When the VNC connection drops, the page falls back to noVNC's own screens: the "Reconnecting..." overlay, error popups and, in some cases, the Connect dialog, which needs a click (issue #342). The dock already shows the connection state, so these screens only bring back the stock noVNC look.

## What Changes

- The web client never shows noVNC's connect dialog, transition overlay, status popups or credentials dialog.
- The web client reconnects by itself after every disconnect, waiting 1, 2 and 4 seconds and then 5 seconds between attempts, until the connection is back. noVNC's own reconnect is turned off.
- While disconnected the dock stays shown with "Reconnecting...", and the reason noVNC got, if any, as the dock status tooltip.
- The page loads the noVNC frame again only when the frame itself failed to load, instead of after every 5 seconds of disconnection.
- The page keeps polling `/api/state` while `vncd` is down instead of giving up after 10 errors with "Service is unavailable", so the desktop follows the window size again after a long outage.
- **BREAKING**: "Disconnect" leaves the dock settings.
- A session that ended still leads to the login page, through the 401 from `/api/state` (built on the `web-password-login` change).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-gateway`: the Web client requirement gains automatic reconnection without noVNC dialogs; the Floating dock requirement drops "Disconnect" and shows "Reconnecting...".

## Impact

- `frontend/static/vncd-hook.js`: reconnect loop with back-off, CSS that hides noVNC's dialogs.
- `frontend/static/vncd-dock.js`: "Reconnecting..." status, no "Disconnect".
- `frontend/static/app.js`: `reconnect=0` for noVNC, frame reload only when the frame did not load.
- Depends on the `web-password-login` change (PR #345), which adds "Log out" and the login page.
