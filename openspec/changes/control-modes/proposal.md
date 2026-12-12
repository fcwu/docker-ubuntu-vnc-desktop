## Why

A desktop that a person and an AI agent share needs one clear answer to "who is driving right now", and the person must be able to change it with one click. Issue #361 asks for control modes and a top bar built around them, for pages that embed DeskDuet in an `<iframe>` as well as for the plain page. The pause from #363 already stops agent input; it is one of these modes seen from the person's side.

## What Changes

- Three control modes: `person` (agent input refused with 423, screenshots still allowed), `agent` (the person watches; their first mouse or key input on the desktop switches to `person`), `shared` (both act, today's behaviour). `CONTROL` sets the mode at start, default `shared`.
- `GET /api/control` and `PUT /api/control {"mode": ...}`, behind the web password and guarded like `/api/type`. `/api/state` reports `control` and `recording`, and `config.topBar`. No MCP tool changes the mode.
- The pause becomes the `person` mode: `agentPaused` is true exactly when the mode is `person`, `POST /api/agent/pause {"paused":true}` switches to `person`, and `{"paused":false}` goes back to the mode before it. The dock's "Pause agent" and "Resume" do the same.
- Agent mode forces recording on (#362). Recording is not in `develop` yet, so the control module calls a recording seam on every mode change and reports `recording` from it; until #371 lands the seam does nothing and `recording` is false.
- A top bar in the web client, shown only when the page URL has `?bar=` or `TOP_BAR` is set. It always shows the mode switch and a recording dot; optional items are chosen by name (`action`, `pause`, `activity`, `clipboard`, `fullscreen`, `logout`). `?bar=none` hides both the bar and the dock. Embedded in an `<iframe>` the bar is compact. The host page can read and switch the mode with `postMessage`. Without `?bar=` or `TOP_BAR` the dock stays as it is.

## Capabilities

### New Capabilities

### Modified Capabilities
- `web-gateway`: control modes and their API, the pause as the `person` mode, the top bar and its `postMessage` interface, the automatic switch from `agent` to `person`.

## Impact

- `vncd/src/control.rs` (new), `vncd/src/activity.rs` (the pause flag moves out), `vncd/src/state.rs`, `vncd/src/web.rs`, `vncd/src/config.rs`.
- `frontend/index.html`, `frontend/static/app.js`, `frontend/static/vncd-bar.js` (new), `frontend/static/vncd-dock.js`.
- README.md and README.zh-TW.md: control modes and the top bar, with an `<iframe>` example.
- PR #371 (recording) wires `Recording` to its recorder and the `activity` bar item to its Activity panel when it lands.
