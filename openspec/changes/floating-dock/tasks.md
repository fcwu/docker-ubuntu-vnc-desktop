## 1. Dock

- [x] 1.1 `vncd-dock.js`: dock, handle, status, controls that click noVNC's and the hook's buttons; hide noVNC's control bar
- [x] 1.2 Show and hide: layout-box hover with margin, recheck before hiding, top-edge reveal, handle tap, pin in `localStorage`
- [x] 1.3 Popovers: extra keys, clipboard, settings bound to noVNC's inputs and the hook's resize setting; one open at a time, close on outside click
- [x] 1.4 Sound: highlighted control while off, once-per-load notice
- [x] 1.5 Keep focus on mousedown; hide controls whose noVNC element is missing; strings through `_()`
- [x] 1.6 Import from `vncd-hook.js`

## 2. Docs

- [x] 2.1 README and README.zh-TW: Quick Start, Features and the Wayland section name the dock
- [x] 2.2 ARCHITECTURE.md: the dock

## 3. Verify

- [x] 3.1 `node --check` (no Rust change; `make test` and `make lint` run in CI)
- [x] 3.2 Chrome on labwc: hide, reveal, resting pointer, pin, every control, sound notice
- [x] 3.3 Chrome on xfce4: no sound control; `RESOLUTION` disables fit and resize setting
