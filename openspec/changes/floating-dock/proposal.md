## Why

noVNC's stock control bar is a blue tab on the left edge with a column of buttons. It covers the desktop's left side, its icons give no hint of what they do, and the sound button and the "Resize desktop with window" setting, which users need to know about, are hard to find.

## What Changes

- A floating dock at the top center of the page replaces noVNC's side control bar: connection status, sound, extra keys, clipboard, fit to window, full screen, settings and pin.
- The dock hides two seconds after the pointer leaves it and leaves a small handle at the top. It comes back when the pointer reaches the top edge or the handle, and stays while the pointer is over it or a popover is open. The pin keeps it shown, per browser.
- Settings is a popover with the settings the web client uses: resize desktop with window, local scaling, quality, view only, and disconnect.
- In the Wayland images the sound button is highlighted while the sound is off, and a notice at the bottom says so once per page load.
- The dock drives noVNC's own controls, so connection, keys, clipboard and settings keep noVNC's behavior.

## Capabilities

### New Capabilities

### Modified Capabilities
- `web-gateway`: the web client gets the floating dock; the fit-to-window button moves into it.

## Impact

- New `frontend/static/vncd-dock.js`, imported by `vncd-hook.js`.
- noVNC's control bar stays in the page, hidden; no change to the noVNC sources fetched at build time.
- README Quick Start, Features and the Wayland section name the dock; ARCHITECTURE.md describes it.
- No server change.
