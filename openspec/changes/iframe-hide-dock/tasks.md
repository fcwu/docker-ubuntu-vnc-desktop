## 1. Client

- [x] 1.1 `app.js`: decide the dock from `?dock=` and `window.parent !== window`, pass `dock=0|1` to the noVNC frame, show only failures in its message when the dock is hidden
- [x] 1.2 `app.js`: log out on `{"deskduet": "logout"}` from the parent window
- [x] 1.3 `vncd-dock.js`: with `dock=0`, keep noVNC's control bar hidden and hide the dock, its handle and the sound notice; expose the state for checks

## 2. Docs and check

- [x] 2.1 README.md and README.zh-TW.md: `<iframe>` example with `?dock=`, `allow` for the clipboard, logout message, cookie limit
- [x] 2.2 Image check (`ubuntu:26.04`, `xfce4`) with a local host page: embedded, embedded `?dock=1`, top-level `?dock=0`; keyboard reaches the desktop inside the iframe; logout message
