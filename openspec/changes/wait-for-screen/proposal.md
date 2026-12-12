## Why

After an action an agent cannot tell whether the page finished loading or a dialog appeared, so it calls `screenshot` in a loop. Every call puts a full image in its context and most show nothing new. Issue #364.

## What Changes

- New MCP tool `wait` and endpoint `POST /api/wait`, both part of the agent API:
  - `until: "change"` returns as soon as the screen differs from the last screenshot the agent API handed out, or from the screen at the moment of the call when there was none or `since: "now"` is given.
  - `until: "idle"` returns once the screen has not changed for `idle_ms`.
  - `timeout_ms`, optional `region` to watch part of the screen, and `screenshot: true` to get a picture with the answer. The answer says whether the wait timed out.
- Change is detected from the damage the display already reports: XDamage on Xvnc, wlr-screencopy with damage on labwc, the screen cast's new frames on GNOME. No screenshot polling.
- Pictures are compared as downscaled grayscale grids with a small threshold, so a blinking text cursor or the panel clock does not count as a change.
- The comparison lives in its own module, `vncd/src/settle.rs`, so screen recording (#362) can use the same "settled" check.

## Capabilities

### New Capabilities

### Modified Capabilities
- `web-gateway`: the wait API and the `wait` MCP tool.

## Impact

- New `vncd/src/settle.rs` (thumbnails, comparison, the wait state machine) and `vncd/src/wait.rs` (request, answer, the loop over a screen watch).
- `Agent` gets `watch()`; `xagent.rs`, `wlagent.rs` and `gnome/agent.rs` implement it. x11rb gains its `damage` feature.
- `Screenshot` carries the thumbnail so `screenshot` calls record what the agent last saw.
- `mcp.rs` and `web.rs`: the tool and the route.
- README.md and README.zh-TW.md document the tool.
