## ADDED Requirements

### Requirement: Wait API
`POST /api/wait`, part of the agent API, SHALL accept a JSON object with `until` of `change` or `idle`, `timeout_ms` (default 10000, 1 to 60000), `idle_ms` (default 1000, 100 or more and below `timeout_ms`, only for `idle`), `since` of `screenshot` or `now` (default `screenshot`, only for `change`), an optional `region` of `x`, `y`, `width`, `height` in screen pixels, `screenshot` (default false) and optional `max_width` and `max_height` for that picture. Invalid requests SHALL get 400 with an error message.

With `until: "change"` the call SHALL return as soon as the screen, or the region, differs from the reference: the last screenshot the agent API returned when `since` is `screenshot` and there was one of the current screen size, otherwise the screen at the start of the call. With `until: "idle"` the call SHALL return once the screen, or the region, has not changed for `idle_ms`. Otherwise it SHALL return at `timeout_ms`.

The answer SHALL be `{"code":200,"data":{...}}` with `timed_out`, `changed` (whether a change was seen), `elapsed_ms`, `screen_width` and `screen_height`, and with `screenshot: true` also `image` (a base64 PNG) with its `width` and `height`. A screenshot returned this way or through `screenshot` SHALL become the reference for the next `change`.

Changes SHALL be detected from the damage the display server reports, not by reading the screen in a loop, where the display server supports it. A change SHALL be measured on 8x8 pixel cells of gray values, so that a blinking text cursor or a changing clock does not count as a change of the whole screen.

#### Scenario: Page settles
- **WHEN** an agent opens a page in Chromium and posts `{"until":"idle","idle_ms":1000,"timeout_ms":15000}`
- **THEN** the answer comes after the page stopped changing for one second, with `timed_out` false

#### Scenario: Nothing happens
- **WHEN** the desktop is idle and an agent posts `{"until":"change","since":"now","timeout_ms":2000}`
- **THEN** the answer comes after about two seconds with `timed_out` true and `changed` false

#### Scenario: Dialog after a screenshot
- **WHEN** an agent took a screenshot, then a dialog opened, then the agent posts `{"until":"change"}`
- **THEN** the answer comes at once with `timed_out` false

#### Scenario: Blinking cursor
- **WHEN** a terminal with a blinking cursor is the only thing moving and an agent posts `{"until":"idle","idle_ms":500}`
- **THEN** the answer comes after about half a second with `timed_out` false

#### Scenario: Agent API off
- **WHEN** `AGENT_API=false` and a client posts to `/api/wait`
- **THEN** the answer is 404

## MODIFIED Requirements

### Requirement: MCP endpoint
`POST /api/mcp` SHALL implement the MCP Streamable HTTP transport without sessions: each request carries one JSON-RPC 2.0 message; requests get an `application/json` response, notifications get 202 with no body, and `GET` gets 405. It SHALL support `initialize`, `ping`, `tools/list` and `tools/call` with the tools `screenshot`, `click`, `move`, `drag`, `scroll`, `key`, `type`, `list_windows` and `wait`, which behave like the HTTP API. `screenshot` SHALL return an image content item and a text item with the screen size. `wait` SHALL return a text item with the answer, structured content with the same fields, and an image content item when a screenshot was asked for. Tool failures SHALL be returned as results with `isError: true`; unknown methods as JSON-RPC error -32601.

#### Scenario: Tool discovery
- **WHEN** an MCP client sends `initialize` and then `tools/list`
- **THEN** the result lists the nine tools with JSON Schema input schemas

#### Scenario: Screenshot tool
- **WHEN** an MCP client calls `screenshot` with `{"max_width":1024}`
- **THEN** the result holds a PNG image at most 1024 pixels wide and the text `screen 1920x1080` for a 1920x1080 screen

#### Scenario: Wait tool
- **WHEN** an MCP client calls `wait` with `{"until":"change","since":"now","timeout_ms":1000}` on an idle desktop
- **THEN** the result says `timed_out` true and holds no image
