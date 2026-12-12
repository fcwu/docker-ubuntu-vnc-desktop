## Context

`vncd` does not keep a copy of the framebuffer: `/websockify` only relays RFB bytes while a browser is connected. Every flavor can however be told when the screen changes without reading it in a loop: Xvnc implements the DAMAGE extension, labwc's wlr-screencopy has `copy_with_damage`, which completes only after something changed, and on GNOME `vncd` already receives every new frame of the screen cast in `gnome::screen::Screen`.

## Decisions

### A watch per flavor, one comparison for all
`Agent::watch()` returns a `Watch` whose `next(deadline)` gives the current picture on the first call and afterwards the next picture after the display reported damage, or `None` at the deadline. Damage is a hint, not a verdict: whether the screen really changed is decided by `settle`, the same way for all flavors.

The X watch opens its own connection and does not take the agent's input lock, so input keeps working during a wait. It asks DAMAGE for `NonEmpty` reports on the root window and reads the screen at most every 100 ms while damage keeps coming. Without DAMAGE it falls back to reading the screen every 250 ms.

### Thumbnails and threshold
A picture is reduced to the mean gray value of each 8x8 pixel cell. A cell changed when its value moved by 16 or more out of 255; a picture changed when more than `max(3, cells / 2000)` cells changed, about 8 cells on a 1280x800 screen. A blinking text cursor touches one or two cells and the panel clock a handful; a page load, a dialog or a menu touches hundreds. With `region`, the cells covering the region are compared, so a small region notices small changes.

`idle` compares each picture with the picture of the last change, not the previous one, so a slow fade still counts.

### What the caller last saw
The MCP transport has no sessions, so `vncd` remembers the thumbnail of the last screenshot the agent API returned, from `screenshot`, `GET /api/screenshot` or `wait` with `screenshot: true`, for all callers together. `until: "change"` compares with it by default. When there is none, its size differs from the screen, or `since: "now"` is given, the screen at the start of the call is the reference.

### Limits
`timeout_ms` defaults to 10000 and is at most 60000, below common MCP client timeouts. `idle_ms` defaults to 1000, at least 100 and below `timeout_ms`.

### Shared with recording
`settle::Thumb` and `settle::Waiter` do not know about X, Wayland or HTTP. Recording (#362) can feed it frames to decide when a step's screen has settled.

## Risks

- A video or animation never goes idle; `idle` then times out, which the answer says.
- Changes smaller than the threshold, such as one typed character on a full-screen watch, are not reported; a `region` around the field reports them.
