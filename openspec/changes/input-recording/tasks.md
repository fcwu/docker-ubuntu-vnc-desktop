## 1. Comparison and settle check

- [ ] 1.1 Tests: `Thumb` from RGB, `changed_percent` ignores small gray noise and counts real changes, size change is 100%, `Settle` reports settled after the quiet time
- [ ] 1.2 `settle.rs`

## 2. Window logic

- [ ] 2.1 Tests: input opens a window and asks for a before frame; `RECORD=agent` ignores person input outside a window and lists it inside; samples under the threshold are dropped, above it kept with the pending inputs; the window closes `RECORD_AFTER_MS` after the last input with a settled frame; new input extends it; typed text counted unless `RECORD_TEXT`
- [ ] 2.2 `record.rs`: settings, `Window`, ring buffer with record and byte limits, `ACTION_LOG_DIR` writes, sampler task
- [ ] 2.3 Tests and `vncinput.rs`: follow the RFB client stream, report keys, buttons and wheel, stop on unknown types

## 3. Wiring

- [ ] 3.1 `Agent::capture`; `screenshot` on top of it in all three backends
- [ ] 3.2 `config.rs`: the `RECORD*` and `ACTION_LOG_DIR` variables with tests
- [ ] 3.3 `/api/input` and MCP tools accept `note`; agent input waits for the before frame
- [ ] 3.4 `/websockify`, `/api/type` and Browser API connections feed the recorder
- [ ] 3.5 `GET /api/actions` and `/api/actions/<seq>.jpg` with tests
- [ ] 3.6 `cargo fmt`, `clippy -D warnings`, `cargo test`

## 4. Web client and docs

- [ ] 4.1 Dock "Activity" popover with thumbnails
- [ ] 4.2 README.md and README.zh-TW.md: settings and endpoints

## 5. Verification

- [ ] 5.1 xfce4 image: agent session through `/api/input`, records and frames look right, CPU while recording measured
- [ ] 5.2 labwc image: the same
