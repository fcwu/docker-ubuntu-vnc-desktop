## 1. Backend

- [x] 1.1 Tests: mode transitions and resume in `control.rs`; `CONTROL` parsing; `/api/control` GET and PUT, guard and password; 423 for `/api/input`, agent `/api/type` and MCP input tools in `person` mode; screenshots still work; pause maps to `person` and resume goes back; the page's `/api/type` switches `agent` to `person`; `/api/state` reports `control`, `recording`, `config.topBar`; a change ends the long poll; no MCP tool changes the mode
- [x] 1.2 `control.rs`: `Mode`, `Control`, `Recording` seam and `NoRecording`
- [x] 1.3 `config.rs`: `CONTROL` and `TOP_BAR`; `activity.rs`: drop the pause flag
- [x] 1.4 `state.rs`: `Control` in `AppState`, snapshot fields, `set_control`, `person_input`, pause through control
- [x] 1.5 `web.rs`: `/api/control`, pause through control, page `/api/type` switch
- [x] 1.6 `cargo fmt`, `clippy -D warnings`, `cargo test`, as root and as `--user 1000:1000`

## 2. Web client

- [x] 2.1 `vncd-bar.js`: bar, items, compact, `postMessage`; `index.html` loads it
- [x] 2.2 `app.js`: tell the frame when a bar or `none` is chosen
- [x] 2.3 `vncd-dock.js`: hide in bar mode, automatic switch in `agent` mode, pause text for `person`

## 3. Docs and check

- [x] 3.1 README.md and README.zh-TW.md: control modes and the top bar, with an `<iframe>` example
- [x] 3.2 xfce4 image: screenshots of the bar in each mode, embedded and not; agent input refused in `person`; the person's input switches `agent` to `person`

## 4. After #371

- [ ] 4.1 Implement `Recording` on the recorder: `agent` mode records agent input whatever `RECORD` says; `recording()` drives the dot
- [ ] 4.2 The `activity` bar item opens #371's Activity panel
