## 1. Comparison

- [ ] 1.1 Tests: thumbnails of RGB pictures, crop to a region, a blinking cursor and a clock do not count, a dialog does; `Waiter` for `change` and `idle` with timeouts
- [ ] 1.2 `settle.rs`: `Thumb`, `Waiter`

## 2. Watching the screen

- [ ] 2.1 `Agent::watch()` and `Watch`; `Screenshot` carries its thumbnail
- [ ] 2.2 X: DAMAGE on the root window, with a timed fallback
- [ ] 2.3 labwc: screencopy with damage
- [ ] 2.4 GNOME: new frames of the screen cast

## 3. API

- [ ] 3.1 Tests: `wait` request validation and the loop against a fake watch; MCP `tools/list` lists `wait`; `POST /api/wait` answers and is off with the agent API
- [ ] 3.2 `wait.rs`, the MCP tool and the route; screenshots record what was seen
- [ ] 3.3 `cargo fmt`, `clippy -D warnings`, `cargo test`

## 4. Docs and check

- [ ] 4.1 README.md and README.zh-TW.md: the `wait` tool and `POST /api/wait`
- [ ] 4.2 Image check on xfce4 and labwc: `wait idle` returns after a page in Chromium settles; `wait change` with nothing happening times out
