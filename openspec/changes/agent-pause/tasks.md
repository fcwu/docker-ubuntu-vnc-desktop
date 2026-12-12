## 1. Backend

- [x] 1.1 Tests: `describe()` summaries; `/api/input`, agent `/api/type` and MCP input tools give 423 / tool error while paused; screenshot, windows and the page's `/api/type` still work; `/api/state` reports `agentPaused` and `agentAction`; `/api/agent/pause` guard
- [x] 1.2 `activity.rs`: `Activity` and `describe()`
- [x] 1.3 `state.rs`: `Activity` in `AppState`, `agentPaused` and `agentAction` in the snapshot, notify on change; `InputGate` for `AppState`
- [x] 1.4 `web.rs`: pause API, 423 in `api_input` and `api_type`, record actions; `mcp.rs`: gate the input tools
- [x] 1.5 `cargo fmt`, `clippy -D warnings`, `cargo test`

## 2. Web client

- [x] 2.1 `vncd-hook.js`: `X-Vncd-Client: page` on `/api/type`
- [x] 2.2 `vncd-dock.js`: `/api/state` long poll, "Agent working" status with the last action, "Pause agent" / "Resume", pointer and ripple overlay, take-over setting

## 3. Docs and check

- [x] 3.1 README.md and README.zh-TW.md
- [x] 3.2 Build an `xfce4` image; drive clicks through `/api/input`, screenshot the pointer, ripple and "Agent working"; pause and see 423; resume
