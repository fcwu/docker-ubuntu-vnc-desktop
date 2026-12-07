## Why

The clipboard between the browser client and the desktop does not work (fcwu/docker-ubuntu-vnc-desktop#272) and non-Latin-1 text such as Chinese comes out garbled (fcwu/docker-ubuntu-vnc-desktop#269). Reproduced on `ubuntu:24.04` + `xfce4` in Chrome on macOS:

- Browser to desktop: text typed into the noVNC clipboard panel never reaches the X clipboard, not even ASCII. libvncserver 0.9.14 advertises the Extended Clipboard pseudo-encoding, so noVNC 1.7.0 announces new text with a `Notify` message. libvncserver never answers a client `Notify` with a `Request`, so the text is never transferred, and x11vnc never receives it.
- Desktop to browser: x11vnc 0.9.16 (and 0.9.17 upstream) only implements the classic `ServerCutText` path, which RFB defines as Latin-1, and never uses libvncserver's UTF-8 hooks. The UTF-8 bytes of `desktop 桌面 複製` arrive in noVNC as `desktop æ¡é¢ è¤è£½`.
- noVNC 1.7.0 offers only the side-panel textarea. It does not read or write the browser's clipboard, so a user must paste into the panel and copy out of it by hand.

The fix cannot come from x11vnc arguments or the noVNC version: neither x11vnc release can carry UTF-8 text over RFB.

## What Changes

- `vncd` gets a clipboard bridge to the X server on `:1`. It watches the `CLIPBOARD` selection and reads it as `UTF8_STRING` (falling back to `STRING`), and it can take ownership of `CLIPBOARD` and `PRIMARY` to serve text that came from the browser.
- The gateway adds a WebSocket endpoint `/api/clipboard` that carries UTF-8 clipboard text both ways as JSON messages, behind the same authentication and URL-root rewriting as the other API paths.
- The web client stops using noVNC's RFB clipboard path. A module injected into noVNC syncs over `/api/clipboard`:
  - when the VNC view gains focus it reads the browser clipboard with the async Clipboard API and sends new text to the desktop;
  - when the desktop clipboard changes it writes the text to the browser clipboard;
  - the noVNC clipboard panel shows the desktop text and sends edits over the same channel, so it works with Chinese text and in insecure contexts where the async Clipboard API is missing.
- x11vnc keeps its own clipboard handling for native VNC viewers on port 5900; their Latin-1 limit stays and is documented.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-gateway`: adds the clipboard WebSocket endpoint and the web client's clipboard sync.
- `desktop-runtime`: adds the X clipboard bridge.

## Impact

- Code: new `vncd/src/clipboard.rs` and `vncd/src/xclip.rs`, a route in `vncd/src/web.rs`, startup in `vncd/src/main.rs`; `frontend/static/vncd-hook.js` and `frontend/index.html`.
- Dependencies: `x11rb` (pure Rust X11 protocol, no libxcb), keeping the static musl build.
- Browsers: automatic sync needs a secure context (HTTPS or `localhost`) and Chrome's clipboard permission, which Chrome asks for once per site. Elsewhere the panel is the fallback.
- Docs: README gets a clipboard section.
