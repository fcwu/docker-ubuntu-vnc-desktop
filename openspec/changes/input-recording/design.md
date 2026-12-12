## Context

`vncd` relays RFB bytes between noVNC and the VNC server without decoding the framebuffer, so it holds no current frame. The agent backends already capture the screen on demand: X `GetImage` in `xagent.rs`, wlr-screencopy in `wlagent.rs`, the screen cast in `gnome/agent.rs`. Each of them turns the capture into a packed RGB `Picture` and then into PNG. The MCP `wait` tool (#364, merged first) added `settle.rs`, which compares pictures as 8x8 pixel cells, and a `Watch` per backend that hands out pictures when the display reports damage.

## Goals / Non-Goals

**Goals:** record what the screen showed around each input with few stored frames; cheap enough for a NAS; one comparison and settle check that #364 can reuse.

**Non-Goals:** video; parsing CDP traffic; telling password fields apart; persistence beyond `ACTION_LOG_DIR`.

## Decisions

### Frames come from the agent capture
`Agent::picture() -> Picture` returns the whole screen as RGB; `screenshot` becomes a default method on top of it through `Screenshot::from_rgb`. Recording compares full-size pictures and scales only the kept ones to 1280 pixels wide for JPEG.

Sampling through `Watch` instead would skip the capture while nothing is drawn, but the wlr-screencopy damage request cannot be polled with a deadline of now without losing damage, so recording captures on its interval and leaves that to a later change.

The issue assumed `vncd` keeps the latest framebuffer. It does not, and decoding RFB in the relay would cost CPU all the time. Instead the "before" frame is captured when the input arrives:
- agent input (`/api/input`, MCP) waits for that capture before it runs, so the frame is truly before;
- person input (VNC, `/api/type`) is not delayed: the capture starts at once, so on a fast desktop the "before" frame may already show the first effect of the input.

### Change filter
Recording uses `settle::Thumb` from #364: the mean gray value of every 8x8 pixel cell. The one addition is `Thumb::changed_percent`, the share of cells whose gray changed by `CELL_DELTA` or more; a size change counts as 100%. `Thumb::differs`, with its fixed cursor-sized allowance, answers "did anything change" for `wait`; recording needs a tunable percentage, `RECORD_THRESHOLD`, so it compares the percentage instead. A blinking text cursor or a clock tick changes a few cells, well under 0.1%.

The default threshold is 0.1%, not the 0.5% the issue suggested: measured at 1920x1080, labwc's desktop menu changes 0.46% of the thumb and would be dropped at 0.5%, while 20 pointer moves and the panel clock stayed at or below 0.01% in both xfce4 and labwc.

Whether the window ended on a still screen comes from the `wait` tool's own idle check: each window feeds a `settle::Waiter` with `Until::Idle(1 s)`, and the settled frame is marked `still` when that waiter says the screen has been idle.

### Window logic is a pure state machine
`record::Window` holds the time of the last input, the last kept thumb and the inputs not yet attached to a kept frame. It answers: does this input open a window (the caller then captures the before frame), is this sample kept, and is this the last sample. It takes times as arguments so tests drive it without sleeping.

The sampler is one tokio task per open window: every `RECORD_INTERVAL_MS` it captures in `spawn_blocking`, asks the window, and stores kept frames. When `RECORD_AFTER_MS` have passed since the last input it takes the settled frame, always keeps it, and ends.

### Who acted, and which input opens a window
`/api/input` and MCP tools are the agent. `/websockify` key presses, button presses and wheel turns, and `/api/type`, are the person; plain pointer motion is not recorded and does not open a window, since a moving hand would keep recording all the time. With `RECORD=agent` person input inside an open window is listed but neither opens nor extends a window. With `RECORD=all` it does both.

`vncinput` follows the client-to-server RFB stream after the handshake (ClientInit, then messages of known lengths) and reports key and button events. On an unknown message type it stops following that connection, logging once, and the bytes keep flowing unchanged.

### Typed text
With `RECORD_TEXT=false` a `type` action stores `chars` only, and person key presses of printable characters add to a `chars` count. Chords such as `ctrl+l` and named keys such as `Return` are stored as keys. With `RECORD_TEXT=true` the text itself is stored.

The MCP tools from #370 that change the desktop without input events, `exec`, `write_file` and `clipboard_set`, are agent input too: a command can open a window, and a file or the clipboard is what the next click or paste works on. They are recorded after the pause check and argument checks, before they run. An `exec` command and `clipboard_set` text follow `RECORD_TEXT` like typed text, since a command line can hold a token as easily as a text field. `write_file` stores the path and size only; the content can be large or binary and is in the file anyway.

### Storage
A ring buffer keeps at most 500 records and 64 MiB of JPEG; the oldest go first. Frames are JPEG at quality 70 through `jpeg-encoder`, a dependency-free crate. With `ACTION_LOG_DIR` every record is also written there as `<seq>.json` and `<seq>.jpg`; write errors are logged, never fatal. Sequence numbers start at 1 and only grow.

### API
`GET /api/actions?since=N` returns records with `seq > N`, oldest first, with `recording` telling whether a window is open. `GET /api/actions/<seq>.jpg` returns the frame or 404 once it left the buffer. Both are served whether or not `AGENT_API` is on, behind the web password like every other path. With `RECORD=off` the list is empty.

### Run-time switch
The mode lives in `Window` behind the recorder's mutex, so a change and the window it closes are one step. Turning recording off abandons the open window: the sampler sees the window gone at its next check and ends, and the pending inputs go into a settled record without a frame, so nothing the agent did between the last kept frame and the switch is lost. `/websockify` always follows the client stream, since the mode can turn to `all` while a connection is open; following costs a few comparisons per message.

`PUT /api/record` uses the same guard as `/api/type`: same-site requests with a JSON body only, behind the web password. A change bumps the state id, so `/api/state` long polls and the dock see it. The MCP endpoint has no tool for it on purpose.

### Dock
An "Activity" control opens a popover listing records newest first with a thumbnail, time, who, the inputs and the note; it polls `/api/actions?since=` every 2 seconds while open. Clicking a thumbnail opens the full frame in a new tab.

## Risks / Trade-offs

- [Capture cost on weak hosts] → sampling only inside windows, at 1280 pixels wide, comparison on 160 pixel thumbs; the PR reports measured CPU.
- [Before frame of person input can be late] → documented; agent input, the main use, is exact.
- [Frames show passwords on screen, typed text off by default] → everything is behind the web password; `RECORD=off` turns it off.
