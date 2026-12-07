## Context

The browser client runs noVNC 1.7.0 in an iframe and reaches x11vnc 0.9.16 (libvncserver 0.9.14) through the `/websockify` bridge in `vncd`. Both clipboard directions break inside the VNC stack (see proposal), and the bridge only sees an opaque RFB stream: server messages cannot be framed without decoding every framebuffer encoding, so `vncd` cannot rewrite clipboard messages in flight.

## Goals / Non-Goals

**Goals:**
- Text, including CJK, copies both ways between the browser and the desktop in the web client.
- Copy and paste need no extra steps in Chrome over HTTPS or `localhost` once the clipboard permission is granted.
- The panel still works where the async Clipboard API does not.
- The parts that do not need X are unit-tested: message format, size limit, hub fan-out, selection target handling and the WebSocket route.

**Non-Goals:**
- UTF-8 for native VNC viewers on port 5900. That needs a VNC server with Extended Clipboard support (for example TigerVNC), which is a larger change.
- Images, rich text or files on the clipboard.
- Syncing `PRIMARY` (mouse selection) from the desktop to the browser.

## Decisions

### A side channel instead of fixing RFB clipboard
`vncd` already terminates HTTP and knows the X display, so it carries clipboard text over its own WebSocket and talks to X directly. Alternatives:
- Patch or replace x11vnc. No packaged x11vnc supports UTF-8 cut text; replacing the VNC server touches every flavor and option.
- Rewrite RFB messages in the `/websockify` bridge. Server-to-client messages cannot be framed without decoding Tight/ZRLE rectangles.

### X access with x11rb on a dedicated thread
The bridge uses `x11rb`'s pure-Rust connection with the XFIXES extension, so the binary stays static. It runs on its own OS thread because the X protocol client is blocking; it talks to the async side through channels. The thread:
- connects to `:1`, creates an unmapped window and asks XFIXES for `SetSelectionOwner` events on `CLIPBOARD`;
- on an owner change by another client, converts `CLIPBOARD` to `UTF8_STRING` (then `STRING`, decoded as Latin-1) into a property on its window and reads it, following `INCR` transfers; it gives up after 2 seconds;
- on text from the browser, stores it and takes `CLIPBOARD` and `PRIMARY`; it answers `SelectionRequest` for `TARGETS`, `UTF8_STRING`, `STRING`, `TEXT` and `text/plain;charset=utf-8`, and drops the text on `SelectionClear` for both selections;
- reconnects every second when the X connection fails, because `/api/reset` restarts Xvfb.

Alternative considered: spawn `xclip`/`xsel` and poll. It adds a package, a process per poll and a polling delay.

### Hub and message format
A `ClipboardHub` keeps the latest text and fans out changes with a tokio broadcast channel. Each change records which WebSocket connection it came from, so the sender does not get its own text back; changes from X have no origin. Messages are JSON text frames: server to client `{"text": "...", "initial": bool}` and client to server `{"text": "..."}`. On connect the server sends the current text with `initial: true`, which the client shows in the panel but does not write to the browser clipboard, so opening the page never overwrites the local clipboard. Text over 1 MiB of UTF-8 is dropped in both directions and logged.

### Client sync rules
The hook keeps `lastSynced`, the text both sides last agreed on, and `pendingWrite`, desktop text that arrived while the page had no focus.
- Desktop change: update the panel and `lastSynced`; write to the browser clipboard if the document has focus, otherwise keep it in `pendingWrite`.
- Focus: if `pendingWrite` is set, write it and stop. Otherwise read the browser clipboard and send it if it differs from `lastSynced`.
- Panel edit: send the textarea value.
The hook detaches noVNC's own listeners (`clipboard` on each new RFB object and `change` on the textarea) so the garbled RFB text never reaches the panel or the clipboard.

## Risks / Trade-offs

- [Chrome asks for clipboard permission the first time the page reads] → The panel keeps working when the user denies it; README explains the prompt.
- [Plain HTTP on a non-localhost host has no `navigator.clipboard`] → Panel fallback; README recommends HTTPS (`SSL_PORT`).
- [Two clipboard owners: x11vnc also reacts to selection changes] → Harmless for the web client, which ignores RFB clipboard messages; native viewers keep Latin-1 behavior.
- [On macOS, Cmd+V in the browser sends Meta+V to the desktop] → Unchanged keyboard behavior; paste in the desktop with Ctrl+V or Ctrl+Shift+V in terminals.
