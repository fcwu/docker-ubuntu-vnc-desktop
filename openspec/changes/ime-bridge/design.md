## Context

noVNC 1.7.0 attaches its `Keyboard` to the canvas. Its keydown handler calls `preventDefault` on every key, and a canvas is not editable, so the browser never starts a composition. Keys pressed with an input method active arrive with `keyCode` 229 and their physical `code`, and noVNC sends the Latin keysym of that key.

A probe on the `agent-api-xfce4` image sent CJK keysyms with `rfb.sendKey`. Xvnc logged `Added unknown keysym ... to keycode N` for the first characters and `Failure adding new keysym` after about twenty, and in one run xev decoded `中` as the character sent right after it, because both had been put on keycode 248. RFB keysyms are not a usable path for CJK text.

The agent-api change (PR #330) types text through XTEST: it borrows keycodes that have no symbols, binds one per character, waits for clients to apply the new mapping, and clears the borrowed keycodes after the request.

## Goals / Non-Goals

**Goals:**
- Typing with the host's input method works in the noVNC view of the bundled web client, in Chrome, Safari and Firefox on macOS.
- Keys without composition behave as before, so the change is invisible to users who never use an input method.

**Non-Goals:**
- Showing the candidate window at the text caret of the desktop application. The client cannot know where that caret is; the last pointer position is the approximation.

## Decisions

### Type committed text on the server through the agent's XTEST input
`/api/type` builds a single `Step::Text` from `agent::char_keysym` and runs it with `Agent::run`, so it shares the keycode borrowing, the mapping delays and the mutex that serialises input with the agent API.
- Alternative: RFB Unicode keysyms from the client. Rejected by the probe above.
- Alternative: put the text on the clipboard and send Ctrl+V. Rejected: it overwrites the user's clipboard and terminals paste with Ctrl+Shift+V.

The route has its own guard, outside the `AGENT_API` switch. Like `/api/upload` it refuses requests whose `Sec-Fetch-Site` marks them as from another site and does not compare `Origin` with `Host`, because reverse proxies often rewrite `Host` and the bridge is on by default. It also requires `application/json`. The 4096 character limit keeps one request short; a composition commits a few characters at a time.

### Retarget noVNC's keyboard to a text field
The hook creates a `<textarea>` inside the noVNC container and, when an RFB object appears, moves `rfb._keyboard` to it: `ungrab()`, swap `_target`, wrap the keydown and keyup handlers, `grab()`. Canvas focus is forwarded to the field, so noVNC's own focus calls keep working. The wrapped handlers return early for events with `isComposing` or `keyCode` 229, leaving them to the browser; every other event goes to noVNC unchanged, which keeps its `preventDefault`, so normal keys never insert text into the field.
- Alternative: a separate field with its own key handling. Rejected: it would duplicate noVNC's keysym and modifier logic.
- This relies on `rfb._keyboard`, a private field. The hook already depends on `_rfbConnectionState`; the image pins `NOVNC_VERSION`, and a startup check logs a warning and leaves the canvas untouched if the field is missing.

### Collect committed text from the field's value
The client tracks `compositionstart`/`compositionend`. After `compositionend`, and on every `input` event outside a composition, it takes the field's value, clears it and sends it. Reading the value instead of `CompositionEvent.data` avoids double sends in browsers that fire an extra `input` after the composition ends (Safari), and also catches text an input method commits without a composition, such as full-width punctuation.

### Keep the order with RFB keys
While a `/api/type` request is in flight, the wrapped `onkeyevent` queues key events instead of sending them; when the request settles the queue is sent in order. Committed text is also queued behind an in-flight request, one request at a time.

### Place the field at the pointer
The field is transparent and 1 px wide outside a composition. During a composition it moves to the last pointer position inside the view, gets a visible background and widens to fit the text, so the user sees the radicals and the browser places the candidate window there.

## Risks / Trade-offs

- [noVNC changes `Keyboard` internals] → The image pins noVNC; the hook checks for `_keyboard`, `_target` and `_eventHandlers` and falls back to the canvas.
- [Latency: each request waits 20 ms after borrowing a keycode and 100 ms before clearing it] → Acceptable for typed text; queued RFB keys show the delay only right after a commit.
- [`/api/type` is reachable without `AGENT_API`] → It can only type, which the VNC connection behind the same password can do already; the origin check stops other sites from driving it.
- [Touch devices] → The bridge is not installed when noVNC reports a touch device, so its on-screen keyboard field keeps working.
