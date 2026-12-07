## 1. vncd clipboard hub and endpoint

- [x] 1.1 `ClipboardHub` with latest text, origin-aware broadcast and the 1 MiB limit; verify unit tests for initial text, fan-out without echo to the sender, and oversized text
- [x] 1.2 JSON message parsing and encoding; verify unit tests for valid, malformed and oversized client messages
- [x] 1.3 `/api/clipboard` WebSocket route; verify in-process tests for the initial message, browser-to-hub, hub-to-browser, `RELATIVE_URL_ROOT` and 401 without credentials

## 2. X clipboard bridge

- [x] 2.1 Selection target handling (supported targets, `TARGETS` list, Latin-1 decoding of `STRING`) as pure functions; verify unit tests
- [x] 2.2 x11rb thread: XFIXES watch, `ConvertSelection` with `UTF8_STRING`/`STRING` fallback and `INCR`, ownership of `CLIPBOARD`/`PRIMARY`, `SelectionRequest`/`SelectionClear`, reconnect loop; verify in the container with `xclip` both ways and after `/api/reset`
- [x] 2.3 Start the bridge from `main`; verify `cargo build --release` for musl succeeds

## 3. Web client

- [x] 3.1 `vncd-hook.js`: channel with reconnect, detach noVNC RFB clipboard listeners, panel send/receive, focus read and desktop write with the `lastSynced`/`pendingWrite` rules; `allow="clipboard-read; clipboard-write"` on the iframe
- [x] 3.2 Verify in Chrome on macOS with `localhost`: ASCII and Chinese text both ways, screenshots under `screenshots/`
- [x] 3.3 Verify the panel path both ways with Chinese text

## 4. Docs and checks

- [x] 4.1 README clipboard section (secure context, permission prompt, native viewers are Latin-1, Ctrl+V on macOS)
- [x] 4.2 `make test` and `make lint` pass; `openspec validate sync-clipboard` passes
