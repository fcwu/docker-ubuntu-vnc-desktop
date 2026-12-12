## 1. Comparison and settle check

- [x] 1.1 Tests: `Thumb::changed_percent` ignores faint changes, the cursor and the clock, counts a menu's cells, and a size change is 100%
- [x] 1.2 `settle.rs` (from #364): add `Thumb::changed_percent`; the still mark uses `Waiter` with `Until::Idle`

## 2. Window logic

- [x] 2.1 Tests: input opens a window and asks for a before frame; `RECORD=agent` ignores person input outside a window and lists it inside; samples under the threshold are dropped, above it kept with the pending inputs; the window closes `RECORD_AFTER_MS` after the last input with a settled frame; new input extends it; typed text counted unless `RECORD_TEXT`
- [x] 2.2 `record.rs`: settings, `Window`, ring buffer with record and byte limits, `ACTION_LOG_DIR` writes, sampler task
- [x] 2.3 Tests and `vncinput.rs`: follow the RFB client stream, report keys, buttons and wheel, stop on unknown types

## 3. Wiring

- [x] 3.1 `Agent::picture`; `screenshot` on top of it in all three backends
- [x] 3.2 `config.rs`: the `RECORD*` and `ACTION_LOG_DIR` variables with tests
- [x] 3.3 `/api/input` and MCP tools accept `note`; agent input waits for the before frame
- [x] 3.4 `/websockify`, `/api/type` and Browser API connections feed the recorder
- [x] 3.5 `GET /api/actions` and `/api/actions/<seq>.jpg` with tests
- [x] 3.6 `cargo fmt`, `clippy -D warnings`, `cargo test`

## 4. Web client and docs

- [x] 4.1 Dock "Activity" popover with thumbnails
- [x] 4.2 README.md and README.zh-TW.md: settings and endpoints

## 5. Verification

- [x] 5.1 xfce4 image: agent session through `/api/input`, records and frames look right, CPU while recording measured
- [x] 5.2 labwc image: the same

## 6. Run-time switch

- [x] 6.1 Tests: `Window::set_mode` closes an open window and returns its inputs; `/api/record` GET and PUT, refusals, off during a window, on after `RECORD=off`; `/api/state` reports `recordMode`
- [x] 6.2 `Recorder::set_mode`, `/api/record`, `recordMode` in `/api/state`, `/websockify` follows the stream in every mode
- [x] 6.3 Activity popover: mode control, synced from `/api/actions`
- [x] 6.4 README.md and README.zh-TW.md: the switch, and why there is no MCP tool for it
- [x] 6.5 xfce4 image: switch off during an agent window, back on, and from the dock

## 7. MCP desktop tools

- [x] 7.1 Tests: `record::tool_input` describes `exec`, `write_file` and `clipboard_set`, keeps commands and clipboard text only with `RECORD_TEXT`, never file content, and skips reads and refused arguments; MCP `clipboard_set` opens a window with the note
- [x] 7.2 `mcp::call` records these tools after the pause check, before they run; dock describes them
- [x] 7.3 README.md and README.zh-TW.md
- [x] 7.4 Rust checks as root and as `--user 1000:1000`
- [x] 7.5 xfce4 image: MCP `exec` opening a window is recorded with the window that appeared
