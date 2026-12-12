## Context

`vncd` relays RFB bytes between noVNC and the VNC server without decoding the framebuffer, so it holds no current frame. The agent backends already capture the screen on demand: X `GetImage` in `xagent.rs`, wlr-screencopy in `wlagent.rs`, the screen cast in `gnome/agent.rs`. Each of them turns the capture into packed RGB and then into PNG.

## Goals / Non-Goals

**Goals:** record what the screen showed around each input with few stored frames; cheap enough for a NAS; one comparison and settle check that #364 can reuse.

**Non-Goals:** video; parsing CDP traffic; telling password fields apart; persistence beyond `ACTION_LOG_DIR`.

## Decisions

### Frames come from the agent capture
`Agent::capture(max) -> Frame` returns RGB scaled to fit `max`; `screenshot` becomes a default method that PNG-encodes a capture. Recording captures at most 1280 pixels wide.

The issue assumed `vncd` keeps the latest framebuffer. It does not, and decoding RFB in the relay would cost CPU all the time. Instead the "before" frame is captured when the input arrives:
- agent input (`/api/input`, MCP) waits for that capture before it runs, so the frame is truly before;
- person input (VNC, `/api/type`) is not delayed: the capture starts at once, so on a fast desktop the "before" frame may already show the first effect of the input.

### Change filter
`settle::Thumb` is a grayscale picture of at most 160x100 pixels made with a box filter from the RGB frame. Two thumbs differ in a pixel when the gray levels are more than 24 apart, which ignores JPEG-like noise and anti-aliasing shifts. `changed_percent(a, b)` is the share of differing pixels; a size change counts as 100%. At 160x90 a blinking text cursor or a clock tick changes well under 0.5%.

`settle::Settle` is fed thumbs with their times and reports the screen as settled once no sample differed from the previous one by more than the threshold for a given quiet time. Recording uses it to mark whether the window ended on a still screen; #364's `wait` can feed the same type.

### Window logic is a pure state machine
`record::Window` holds the time of the last input, the last kept thumb and the inputs not yet attached to a kept frame. It answers: does this input open a window (the caller then captures the before frame), is this sample kept, and is this the last sample. It takes times as arguments so tests drive it without sleeping.

The sampler is one tokio task per open window: every `RECORD_INTERVAL_MS` it captures in `spawn_blocking`, asks the window, and stores kept frames. When `RECORD_AFTER_MS` have passed since the last input it takes the settled frame, always keeps it, and ends.

### Who acted, and which input opens a window
`/api/input` and MCP tools are the agent. `/websockify` key presses, button presses and wheel turns, and `/api/type`, are the person; plain pointer motion is not recorded and does not open a window, since a moving hand would keep recording all the time. With `RECORD=agent` person input inside an open window is listed but neither opens nor extends a window. With `RECORD=all` it does both.

`vncinput` follows the client-to-server RFB stream after the handshake (ClientInit, then messages of known lengths) and reports key and button events. On an unknown message type it stops following that connection, logging once, and the bytes keep flowing unchanged.

### Typed text
With `RECORD_TEXT=false` a `type` action stores `chars` only, and person key presses of printable characters add to a `chars` count. Chords such as `ctrl+l` and named keys such as `Return` are stored as keys. With `RECORD_TEXT=true` the text itself is stored.

### Storage
A ring buffer keeps at most 500 records and 64 MiB of JPEG; the oldest go first. Frames are JPEG at quality 70 through `jpeg-encoder`, a dependency-free crate. With `ACTION_LOG_DIR` every record is also written there as `<seq>.json` and `<seq>.jpg`; write errors are logged, never fatal. Sequence numbers start at 1 and only grow.

### API
`GET /api/actions?since=N` returns records with `seq > N`, oldest first, with `recording` telling whether a window is open. `GET /api/actions/<seq>.jpg` returns the frame or 404 once it left the buffer. Both are served whether or not `AGENT_API` is on, behind the web password like every other path. With `RECORD=off` the list is empty.

### Dock
An "Activity" control opens a popover listing records newest first with a thumbnail, time, who, the inputs and the note; it polls `/api/actions?since=` every 2 seconds while open. Clicking a thumbnail opens the full frame in a new tab.

## Risks / Trade-offs

- [Capture cost on weak hosts] → sampling only inside windows, at 1280 pixels wide, comparison on 160 pixel thumbs; the PR reports measured CPU.
- [Before frame of person input can be late] → documented; agent input, the main use, is exact.
- [Frames show passwords on screen, typed text off by default] → everything is behind the web password; `RECORD=off` turns it off.
