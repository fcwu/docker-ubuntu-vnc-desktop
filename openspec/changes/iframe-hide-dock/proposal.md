## Why

When DeskDuet is embedded in another page with an `<iframe>`, the dock and its status take space and duplicate controls the host page usually has. Issue #361.

## What Changes

- The client page hides the dock, its handle and the "Sound is off" notice when it runs inside an `<iframe>`, so only the desktop shows. Its own progress message ("Resizing the desktop to WxH...") is not shown either; failures still are.
- `?dock=1` on the page URL shows the dock in an iframe anyway; `?dock=0` hides it in a top-level page too.
- noVNC's own control bar stays hidden in every case.
- Without the dock, the clipboard still follows the desktop through the browser's clipboard when the page has focus and the browser allows it, and the host page can log out by posting `{"deskduet": "logout"}` to the frame.
- README: an `<iframe>` example with the parameter, the `allow` attribute for the clipboard, and the cookie limit with a web password.

## Capabilities

### New Capabilities

### Modified Capabilities
- `web-gateway`: the dock can be hidden, by default inside an iframe.

## Impact

- `frontend/static/app.js` decides and passes `dock=0|1` to the noVNC frame; `frontend/static/vncd-dock.js` hides the dock; no server change.
- The session cookie is `SameSite=Strict`, so with `WEB_PASSWORD` set the page logs in inside an iframe only when the host page is on the same site. This change does not alter that.
