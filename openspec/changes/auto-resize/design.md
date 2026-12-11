## Context

`app.js` (the client page) owns the API calls and knows `fixedResolution` from `/api/state`; it already resizes once on page load and on the "Fit desktop to window" message from `vncd-hook.js`, which runs inside the noVNC iframe. Both pages have the same origin, so they share `localStorage`.

## Goals / Non-Goals

**Goals:** the desktop follows the window by default; one switch turns it off per browser.

**Non-Goals:** noVNC's own "Remote resizing" (RFB SetDesktopSize) stays unused; the servers keep refusing it, and `/api/reset` stays the one path that resizes. No server change, no environment variable.

## Decisions

- **The client page watches the window.** `window` `resize` events in `app.js`, debounced 500 ms, call the same `resizeToWindow()` as the button with a `quiet` flag. The iframe always fills the page, so the page size is the view size.
- **Skip work that does nothing.** The client remembers the last size it asked for; a request only goes out when the view differs. `/api/reset` on a Wayland flavor restarts the WebRTC encoder, so repeated equal requests would cost frames.
- **One request at a time.** A resize that arrives while one is running sets a pending flag; the client checks the size again when the request returns.
- **Hidden pages wait.** While `document.hidden`, nothing is sent; `visibilitychange` checks again.
- **Toggle in noVNC Settings, state in `localStorage` (`vncd.autoResize`, `"0"` = off).** The hook adds a checkbox styled like noVNC's own toggles after "Clip to window" and posts `{from:'novnc', autoResize}` to the page when it changes; the page reads the stored value at start. Default on is the absence of the key.

## Risks / Trade-offs

- Several viewers with the toggle on: the last window to change size wins. → Each can turn the toggle off; README says so.
- X11 flavors resize through RANDR and may restart Xvnc when RANDR fails. → Same as the button today; the debounce keeps it to one request per drag.
