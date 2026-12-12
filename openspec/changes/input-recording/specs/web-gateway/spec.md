## ADDED Requirements

### Requirement: Recording mode in the state API
`GET /api/state` SHALL carry `data.config.recordMode`, the current recording mode, `off`, `agent` or `all`. A change of the mode through `/api/record` SHALL end a waiting long poll.

#### Scenario: Recording mode
- **WHEN** a client waits on `/api/state?id=<current id>` and someone puts `{"mode":"off"}` to `/api/record`
- **THEN** the wait ends with a new id and `config.recordMode` is `off`

### Requirement: Recording switch
`GET /api/record` SHALL return `{"code":200,"data":{"mode":M}}` with the current recording mode. `PUT /api/record` with `{"mode":M}`, `M` being `off`, `agent` or `all`, SHALL change the mode at once, in memory, and answer like `GET`; `RECORD` only gives the mode at start. Turning recording off SHALL close an open window: its sampling stops and the inputs not yet attached to a frame are stored in a settled record without a frame. Both SHALL be served whether or not `AGENT_API` is on, SHALL be subject to the web password and `RELATIVE_URL_ROOT` like the other API paths, and `PUT` SHALL refuse with 403 a request whose `Sec-Fetch-Site` is neither `same-origin` nor `none`, with 415 a body that is not `application/json`, and with 400 an unknown mode. No MCP tool SHALL change the mode, so an agent cannot turn off the record of its own actions.

#### Scenario: Turning recording off during a window
- **WHEN** an agent clicks and, while the window is open, a client puts `{"mode":"off"}` to `/api/record`
- **THEN** `/api/actions` reports `recording` false and `mode` `off`, the click is listed in a settled record, and later agent input adds no records

#### Scenario: Turning recording on
- **WHEN** a container started with `RECORD=off` gets `PUT /api/record` with `{"mode":"agent"}`
- **THEN** the next agent input is recorded

#### Scenario: Unknown mode
- **WHEN** a client puts `{"mode":"sometimes"}`
- **THEN** the response is 400 and the mode is unchanged

### Requirement: Action recording
The gateway SHALL record the screen around input according to `RECORD`: `off` records nothing, `agent` (the default) opens recording windows on agent input only, `all` also on the person's input. Agent input is `POST /api/input`, the MCP input tools, the MCP tools `exec`, `write_file` and `clipboard_set`, and agent calls to `POST /api/type`; person input is key presses, mouse button presses and wheel turns on `/websockify`, and `POST /api/type` from the web client's input method bridge. Pointer motion alone SHALL NOT be recorded.

Input that arrives while no window is open SHALL open one; the frame captured before agent input is performed SHALL be kept as the window's first frame. A window SHALL stay open `RECORD_AFTER_MS` (default 5000) after the last input that may open windows; such input extends it. While a window is open the screen SHALL be sampled every `RECORD_INTERVAL_MS` (default 500) and a sample SHALL be kept only when more than `RECORD_THRESHOLD` percent (default 0.1) of the pixels of its downscaled grayscale picture differ from the last kept frame. The sample taken when the window closes SHALL always be kept and marked settled.

Each kept frame SHALL record its sequence number, time, the inputs since the previous kept frame with who did each (`agent` or `person`), and the `note` given with the input. Typed text, `exec` commands and `clipboard_set` text SHALL be stored only when `RECORD_TEXT` is true; otherwise only their number of characters. A `write_file` input SHALL hold the path and the number of bytes written, never the content. A tool call refused for invalid arguments or while the agent is paused SHALL NOT be recorded. Browser API clients connecting and disconnecting SHALL be recorded as records without a frame. Records SHALL be kept in memory, at most 500 records and 64 MiB of frames, dropping the oldest; when `ACTION_LOG_DIR` is set each record SHALL also be written there as `<seq>.json` and its frame as `<seq>.jpg`. An invalid `RECORD`, `RECORD_AFTER_MS`, `RECORD_INTERVAL_MS`, `RECORD_THRESHOLD` or `RECORD_TEXT` SHALL stop the start with an error naming the variable.

#### Scenario: Agent click
- **WHEN** an agent posts a click on a desktop icon with `"note":"open the terminal"` and a terminal window appears 1 second later
- **THEN** `/api/actions` lists a frame without inputs from before the click, a frame showing the terminal whose inputs hold the click with `who` `agent` and the note, and a settled frame about 5 seconds after the click

#### Scenario: Unchanged screen
- **WHEN** an agent moves the pointer over an empty part of the desktop and nothing else changes
- **THEN** the window keeps only the before frame and the settled frame

#### Scenario: Typed text is not stored by default
- **WHEN** an agent types `secret` with `RECORD_TEXT` unset
- **THEN** the record's input is `{"action":"type","chars":6}` and holds no `secret`

#### Scenario: MCP exec
- **WHEN** an MCP client calls `exec` with `{"command":"xdg-open notes.txt"}` and `RECORD_TEXT` unset
- **THEN** a window opens and its records list `{"action":"exec","chars":18}` with `who` `agent`, without the command

#### Scenario: MCP write_file
- **WHEN** an MCP client writes `secret` to `notes.txt` with `RECORD_TEXT=true`
- **THEN** the recorded input is `{"action":"write_file","path":"notes.txt","bytes":6}`

#### Scenario: Person input with the default mode
- **WHEN** `RECORD` is unset and the person clicks in the web client while no window is open
- **THEN** no record is added

#### Scenario: Person input with RECORD=all
- **WHEN** `RECORD=all` and the person presses Return in the web client
- **THEN** a window opens and its records list a `key` input `Return` with `who` `person`

#### Scenario: Recording off
- **WHEN** `RECORD=off` and an agent clicks
- **THEN** `/api/actions` lists no records and no screen is captured

#### Scenario: Log directory
- **WHEN** `ACTION_LOG_DIR=/var/log/actions` and an agent clicks
- **THEN** that directory holds `<seq>.json` for each record and `<seq>.jpg` for each kept frame

### Requirement: Actions API
`GET /api/actions` SHALL return `{"code":200,"data":{"mode":M,"recording":R,"records":[...]}}` with the records in the buffer oldest first; with `since=N` only those with `seq` greater than `N`. Each record SHALL have `seq`, `time` (Unix milliseconds), `kind` (`before`, `change`, `settled` or `event`), `inputs`, and for frames `width`, `height` and `changed` (percent). `GET /api/actions/<seq>.jpg` SHALL return that frame as `image/jpeg`, or 404 when there is none. Both SHALL be served whether or not `AGENT_API` is on and SHALL be subject to the web password and `RELATIVE_URL_ROOT` like the other API paths.

#### Scenario: Incremental listing
- **WHEN** a client has seen records up to 12 and requests `/api/actions?since=12`
- **THEN** only records 13 and later are returned

#### Scenario: Password
- **WHEN** `WEB_PASSWORD` is set and a client requests `/api/actions` without credentials
- **THEN** the response is 401

### Requirement: Input notes
`POST /api/input` SHALL accept an optional string `note` next to `actions`, and every MCP tool SHALL accept an optional string argument `note`. The note SHALL NOT change what the input does and SHALL be stored with the recorded inputs of that request.

#### Scenario: Note through MCP
- **WHEN** an MCP client calls `click` with `{"x":10,"y":10,"note":"focus the editor"}`
- **THEN** the click is performed and its recorded input carries the note `focus the editor`

### Requirement: Activity panel
The dock SHALL have an "Activity" control that opens a popover with the recorded actions, newest first, each with a thumbnail of its frame, its time, who acted, its inputs and note. While open the popover SHALL show new records within 2 seconds. Clicking a thumbnail SHALL open the full frame. The popover SHALL have a control showing the recording mode, `off`, `agent` or `all`, that changes it through `PUT /api/record`, and SHALL follow changes made elsewhere. When recording is off the popover SHALL say so.

#### Scenario: Watching an agent
- **WHEN** the Activity popover is open and an agent clicks through `/api/input`
- **THEN** within a few seconds the popover shows the new frames with the click and `agent`
