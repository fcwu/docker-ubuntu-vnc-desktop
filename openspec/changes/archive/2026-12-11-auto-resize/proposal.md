## Why

The desktop takes the browser window size only when the page opens. After that the user has to press "Fit desktop to window" each time the window changes, and a desktop larger than the window gets clipped. Most people use one browser per container and expect the desktop to follow the window.

## What Changes

- The web client resizes the desktop to the VNC view by itself when the browser window changes size, after the size has been stable for a short while.
- noVNC's Settings panel gets a "Resize desktop with window" toggle. It is on by default and the choice is kept per browser.
- With the toggle off the client behaves as before: only the page load and the "Fit desktop to window" button resize.
- `RESOLUTION` still fixes the size: no automatic resize, and the toggle is disabled.

## Capabilities

### New Capabilities

### Modified Capabilities
- `web-gateway`: adds automatic resize with the browser window and its toggle.

## Impact

- `frontend/static/app.js`: window resize handling.
- `frontend/static/vncd-hook.js`: the toggle in noVNC's Settings panel.
- README "Screen Resolution", ARCHITECTURE.md.
- No server change: it reuses `GET /api/reset`.
- When several browsers view one container with the toggle on, the last window to change size sets the desktop size for all of them; each viewer can turn the toggle off.
