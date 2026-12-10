## 1. Client

- [x] 1.1 `app.js`: debounced window resize, last-asked size, one request at a time, hidden pages wait, quiet automatic resize
- [x] 1.2 `app.js`: read `vncd.autoResize` at start and follow `autoResize` messages from the frame
- [x] 1.3 `vncd-hook.js`: "Resize desktop with window" toggle in Settings, stored in `localStorage`, disabled with `RESOLUTION`

## 2. Docs

- [x] 2.1 README "Screen Resolution": automatic resize, the toggle, several viewers
- [x] 2.2 ARCHITECTURE.md: resize flow

## 3. Verify

- [x] 3.1 `make test` and `make lint`
- [x] 3.2 In Chrome on a labwc and a GNOME container: window resize follows, toggle off stops it and survives a reload, the Fit button still works
- [x] 3.3 With `RESOLUTION` set: no request on window resize, toggle disabled
