## ADDED Requirements

### Requirement: Agent API switch
The agent endpoints `/api/screenshot`, `/api/input`, `/api/windows` and `/api/mcp` SHALL be served only when `AGENT_API` is `true` (also `1` or `yes`); otherwise they SHALL answer 404. They SHALL be subject to `HTTP_PASSWORD` and `RELATIVE_URL_ROOT` like the other API paths. A request whose `Origin` header names a host other than the `Host` header SHALL be refused with 403, and a `POST` whose `Content-Type` is not `application/json` SHALL be refused with 415.

#### Scenario: Disabled by default
- **WHEN** the container runs without `AGENT_API` and a client requests `/api/screenshot`
- **THEN** the response is 404

#### Scenario: Cross-site request
- **WHEN** `AGENT_API=true` and a request to `/api/input` from `http://localhost:6080` carries `Origin: https://evil.example`
- **THEN** the response is 403 and no input is sent to the desktop

#### Scenario: Authentication
- **WHEN** `AGENT_API=true`, `HTTP_PASSWORD` is set and a client posts to `/api/mcp` without credentials
- **THEN** the response is 401

### Requirement: Screenshot API
`GET /api/screenshot` SHALL return the current screen as `image/png` with headers `X-Screen-Width` and `X-Screen-Height` holding the screen size. With `max_width` and/or `max_height` the image SHALL be scaled down, keeping the aspect ratio, to fit those bounds; it SHALL never be scaled up.

#### Scenario: Scaled screenshot
- **WHEN** the screen is 1920x1080 and a client requests `/api/screenshot?max_width=1280`
- **THEN** the response is a 1280x720 PNG with `X-Screen-Width: 1920` and `X-Screen-Height: 1080`

### Requirement: Input API
`POST /api/input` SHALL accept `{"actions": [...]}` and perform the actions in order. Supported actions: `move` (`x`, `y`), `click` (optional `x`, `y`, `button` of `left`, `middle` or `right`, `count`), `down` and `up` (`button`), `drag` (`from`, `to` as `[x, y]`; the pointer SHALL pass through intermediate points with the button held, so window managers and toolkits recognise the drag), `scroll` (optional `x`, `y`, `dx`, `dy` in wheel clicks), `key` (`keys` in xdotool syntax such as `ctrl+shift+t`), `type` (`text`), `wait` (`ms` up to 10000). Coordinates are screen pixels. The gateway SHALL validate the whole list before performing any action and answer 400 with an error message for unknown actions, unknown key names, coordinates outside the screen, more than 100 actions or more than 10000 characters of text.

#### Scenario: Type Chinese text
- **WHEN** a text editor has focus and a client posts `{"actions":[{"type":"type","text":"中文 hello"}]}`
- **THEN** the editor shows `中文 hello`

#### Scenario: Invalid list
- **WHEN** a client posts a `click` followed by `{"type":"key","keys":"ctrl+nosuchkey"}`
- **THEN** the response is 400 naming `nosuchkey` and the click is not performed

### Requirement: Window list API
`GET /api/windows` SHALL return `{"code":200,"data":{"active":A,"windows":[...]}}` with one entry per window in the window manager's `_NET_CLIENT_LIST`: `id`, `title` (UTF-8), `class`, and `x`, `y`, `width`, `height` in screen pixels. `active` is the id of `_NET_ACTIVE_WINDOW` or `null`.

#### Scenario: Open terminal
- **WHEN** a terminal titled `終端機` is open and focused
- **THEN** `windows` contains an entry with title `終端機` and `active` is its id

### Requirement: MCP endpoint
`POST /api/mcp` SHALL implement the MCP Streamable HTTP transport without sessions: each request carries one JSON-RPC 2.0 message; requests get an `application/json` response, notifications get 202 with no body, and `GET` gets 405. It SHALL support `initialize`, `ping`, `tools/list` and `tools/call` with the tools `screenshot`, `click`, `move`, `drag`, `scroll`, `key`, `type` and `list_windows`, which behave like the HTTP API. `screenshot` SHALL return an image content item and a text item with the screen size. Tool failures SHALL be returned as results with `isError: true`; unknown methods as JSON-RPC error -32601.

#### Scenario: Tool discovery
- **WHEN** an MCP client sends `initialize` and then `tools/list`
- **THEN** the result lists the eight tools with JSON Schema input schemas

#### Scenario: Screenshot tool
- **WHEN** an MCP client calls `screenshot` with `{"max_width":1024}`
- **THEN** the result holds a PNG image at most 1024 pixels wide and the text `screen 1920x1080` for a 1920x1080 screen
