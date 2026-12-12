## Why

A person who hands the desktop to an agent cannot see afterwards what the agent did, why, and what the screen showed. A screenshot per action stores many identical frames and misses what changes without input, such as a page finishing loading or a dialog appearing. Issue #362.

## What Changes

- Input opens a recording window. The frame captured just before the first input of a window is its "before" frame. The window stays open `RECORD_AFTER_MS` after the last input; new input extends it.
- While a window is open the screen is sampled every `RECORD_INTERVAL_MS`. A frame is kept only when its downscaled grayscale picture differs in more than `RECORD_THRESHOLD` percent of pixels from the last kept frame. The frame at the end of the window, the settled result, is always kept.
- Each kept frame stores its time and the inputs since the previous kept frame: clicks with positions, keys, typed text or only its length, and who acted, agent or person.
- The MCP tools `exec`, `write_file` and `clipboard_set` (#370) act on the desktop and count as agent input: commands and clipboard text are stored like typed text, files by path and size only.
- `/api/input` and every MCP tool take an optional `note`, the agent's reason, stored with the inputs.
- Browser API clients connecting and disconnecting are recorded as events without a frame.
- Settings: `RECORD` (`off`, `agent`, `all`; default `agent`), `RECORD_AFTER_MS` (5000), `RECORD_INTERVAL_MS` (500), `RECORD_THRESHOLD` (0.1), `RECORD_TEXT` (false), `ACTION_LOG_DIR`.
- Records live in a ring buffer in memory; with `ACTION_LOG_DIR` they are also written as `<seq>.json` and `<seq>.jpg`.
- `GET /api/record` and `PUT /api/record {"mode": ...}` read and change the mode at run time, in memory; `RECORD` is the mode at start. Turning it off closes an open window. `/api/state` reports the mode and the Activity panel has a control for it. No MCP tool changes it: an agent must not be able to turn off the record of its own actions.
- `GET /api/actions` lists records, `GET /api/actions/<seq>.jpg` returns a frame; both behind the web password.
- An "Activity" control in the dock opens a panel with the timeline and thumbnails.
- The picture comparison and the "screen has settled" check are those of the MCP `wait` tool (#364) in `settle.rs`, extended only with the changed-cell percentage.

## Capabilities

### New Capabilities

### Modified Capabilities
- `web-gateway`: action recording, the actions API, input notes and the Activity panel are added as new requirements.

## Impact

- New `vncd/src/record.rs`, `vncd/src/vncinput.rs`; `vncd/src/settle.rs` gains `Thumb::changed_percent`.
- `agent.rs`: the `Agent` trait gets `picture` returning the whole screen as RGB; `screenshot` becomes a default method on top of it. `xagent.rs`, `wlagent.rs`, `gnome/agent.rs` implement `picture`.
- `config.rs` reads the new variables; `state.rs` holds the recorder; `web.rs` feeds it from `/api/input`, `/api/type`, `/websockify` and the Browser API, and serves `/api/actions`; `mcp.rs` accepts `note`.
- New dependency `jpeg-encoder` (pure Rust) for the stored frames.
- `frontend/static/vncd-dock.js` and its CSS: the Activity panel.
- README.md and README.zh-TW.md list the settings and endpoints.
