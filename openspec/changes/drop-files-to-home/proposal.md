## Why

Getting a file from the user's computer into the desktop takes `docker cp` or a mounted volume. Users of the browser client expect to drag a file from Finder or Explorer onto the desktop, the way they would onto a local window.

## What Changes

- Dropping files from the local file manager onto the VNC view uploads them into the desktop user's home directory.
- A new endpoint `POST /api/upload?name=<file name>` streams the request body into the home directory and answers with the stored name. An existing file is never overwritten: the name gets a ` (1)`, ` (2)`, ... suffix before the extension.
- While files are dragged over the view, an overlay says where they go; noVNC's status bar reports the progress and the result.
- Folders in a drop are skipped with a message.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-gateway`: adds the upload endpoint and file drop in the web client.

## Impact

- Code: `vncd/src/upload.rs` (new), `vncd/src/web.rs` (route), `frontend/static/vncd-hook.js` (drop handling inside noVNC).
- Docs: README, ARCHITECTURE API table.
- Security: the endpoint writes files as the desktop user. It is behind `HTTP_PASSWORD` like the rest of the gateway, and it refuses requests that a cross-site page can send without a CORS preflight.
