## Why

The browser's input method does not work in the noVNC view. noVNC keeps focus on a `<canvas>`, and macOS only starts an input method in an editable element, so with Cangjie or Zhuyin active the desktop receives the Latin letters of the radicals instead of the composed characters. The only way to type Chinese today is to install an input method in the image and switch the host back to ABC.

Sending composed characters as Unicode keysyms over RFB does not fix it: Xvnc binds each unknown keysym to a free keycode and never frees it. In a test on the `agent-api` image the table was full after about twenty distinct characters, and later keysyms failed with `Failure adding new keysym`. The text has to be typed on the server, with keycodes that are borrowed and given back, which the agent API's XTEST input already does.

## What Changes

- The gateway adds `POST /api/type` with `{"text": T}`. It types `T` into the focused desktop window through the same XTEST path as the agent API's `type` action. It is always on, independent of `AGENT_API`, sits behind `HTTP_PASSWORD` and `RELATIVE_URL_ROOT`, and refuses requests the browser marks as cross-site, like `/api/upload`, so it also works behind a reverse proxy that rewrites `Host`.
- The web client routes the noVNC keyboard through a text field over the view instead of the canvas. Keys outside a composition go to the desktop over RFB as before. While the browser's input method composes, the field shows the composition next to the last pointer position, and committed text goes to `/api/type`.
- Key events that arrive while committed text is still being typed wait for it, so `中 ` keeps its order.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-gateway`: adds the text input endpoint and the web client input method bridge.

## Non-goals

- Input methods inside the desktop (fcitx5, ibus). Users who want one can still install it.
- Touch devices. noVNC's on-screen keyboard field keeps handling them.
- Other VNC clients. They keep sending keysyms over RFB.

## Impact

- Depends on the `agent-api` change (PR #330) for `vncd/src/xagent.rs` and `agent::char_keysym`; this change lands after it.
- Code: route and handler in `vncd/src/web.rs`; the input bridge in `frontend/static/vncd-hook.js`.
- Docs: README note on typing with the browser's input method; ARCHITECTURE API table.
