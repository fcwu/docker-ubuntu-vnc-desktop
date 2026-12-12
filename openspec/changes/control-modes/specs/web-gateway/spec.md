## ADDED Requirements

### Requirement: Control modes
vncd SHALL hold one control mode, `person`, `agent` or `shared`, in memory. `CONTROL` SHALL set it at start, default `shared`; any other value SHALL stop vncd with an error naming `CONTROL`. In `person` mode agent input SHALL be refused as the pause refuses it: `POST /api/input` and `POST /api/type` without `X-Vncd-Client: page` SHALL answer `423` with `Paused by the user`, and the MCP tools that change the desktop SHALL return a tool error starting with `Paused by the user`; screenshots, the window list and reads SHALL keep working. In `agent` and `shared` mode agent input SHALL be served.

`GET /api/control` SHALL answer `{"code":200,"data":{"mode":M}}`. `PUT /api/control` with `{"mode":M}` SHALL set the mode and answer the same. Both SHALL be served whether or not `AGENT_API` is enabled and SHALL be subject to the web password and `RELATIVE_URL_ROOT`. `PUT` SHALL refuse with 403 a request whose `Sec-Fetch-Site` is neither `same-origin` nor `none`, with 415 a body that is not `application/json`, and with 400 a body without a known `mode`. No MCP tool SHALL read or change the mode.

`GET /api/state` SHALL carry `data.control` (the mode), `data.recording` (bool, true while vncd records agent input) and `data.config.topBar` (the trimmed `TOP_BAR` value or `null`). A change of mode SHALL end a waiting long poll.

#### Scenario: Default
- **WHEN** vncd starts without `CONTROL`
- **THEN** `GET /api/control` answers mode `shared` and agent input is served

#### Scenario: Person mode
- **WHEN** the page sends `PUT /api/control {"mode":"person"}` and an agent posts a click to `/api/input`
- **THEN** the response is 423 with `Paused by the user`, nothing is clicked, and `/api/screenshot` still answers 200

#### Scenario: Start in person mode
- **WHEN** vncd starts with `CONTROL=person`
- **THEN** `/api/state` reports `control` `person` and `agentPaused` true, and agent input gets 423

#### Scenario: Bad mode
- **WHEN** a client sends `PUT /api/control {"mode":"robot"}`
- **THEN** the response is 400 and the mode does not change

#### Scenario: No MCP tool
- **WHEN** an MCP client lists the tools
- **THEN** no tool reads or sets the control mode

### Requirement: Pause is the person mode
`data.agentPaused` SHALL be true exactly when the mode is `person`. Every switch to `person`, by `POST /api/agent/pause {"paused":true}`, `PUT /api/control` or the person taking over, SHALL remember the mode it left. `{"paused":false}` in `person` mode SHALL switch to the remembered mode, or to `shared` when vncd started in `person` mode. Its answer SHALL carry `agentPaused` and `control`.

#### Scenario: Pause and resume in agent mode
- **WHEN** the mode is `agent`, the person clicks "Pause agent", then "Resume"
- **THEN** the mode is `person` after the pause and `agent` after the resume

#### Scenario: Resume after a take over
- **WHEN** the mode is `agent`, the person moves the mouse over the desktop, then clicks "Resume"
- **THEN** the mode is `person` after the movement and `agent` after the resume

#### Scenario: Resume after starting in person mode
- **WHEN** vncd started with `CONTROL=person` and the page posts `{"paused":false}`
- **THEN** the mode is `shared`

### Requirement: Person takes over in agent mode
In `agent` mode the person's first trusted pointer movement, button press, wheel or key press on the desktop in the web client SHALL switch the mode to `person` at once, with no prompt. Text that the web client's input method bridge sends to `/api/type` with `X-Vncd-Client: page` SHALL switch the mode to `person` before it is typed. Input on the bar or the dock SHALL NOT switch it.

#### Scenario: Person moves the mouse
- **WHEN** the mode is `agent` and the person moves the mouse over the desktop
- **THEN** the mode becomes `person` and the agent's next input gets 423

#### Scenario: Person types through the input method bridge
- **WHEN** the mode is `agent` and the page posts text to `/api/type` with `X-Vncd-Client: page`
- **THEN** the text is typed and the mode becomes `person`

### Requirement: Recording follows the control mode
When the mode changes, vncd SHALL tell its recorder the new mode. In `agent` mode the recorder SHALL record agent input whatever `RECORD` says; in `shared` mode it SHALL follow `RECORD`; in `person` mode agent input is refused. `data.recording` SHALL come from the recorder; without a recorder it SHALL be false.

#### Scenario: No recorder yet
- **WHEN** vncd has no recorder and the mode is `agent`
- **THEN** `data.recording` is false

### Requirement: Top bar
The web client SHALL show a top bar above the desktop when the page URL has a `bar` parameter, or else when `config.topBar` is set; the URL SHALL win. The value SHALL list item names separated by commas. The bar SHALL always show the control mode in words and colour with a one-click switch for each mode, and a recording dot that is lit while `recording` is true. The optional items SHALL be `action` (the last agent action), `pause` (Pause agent / Resume), `activity` (shown once recording provides it), `clipboard`, `fullscreen` and `logout` (only with a web password); unknown names SHALL be ignored. The value `none` SHALL show neither bar nor dock. While a bar or `none` is chosen the dock SHALL NOT show; the agent pointer overlay SHALL still show. Without a `bar` parameter and without `TOP_BAR` the dock SHALL show as before and no bar SHALL show. The desktop SHALL fit in the space below the bar. When the page runs inside an `<iframe>` the bar SHALL be compact.

#### Scenario: Bar from the URL
- **WHEN** the page is opened with `?bar=control,action,logout`
- **THEN** the bar shows the mode switch, the recording dot, the last agent action and Log out, and the dock does not show

#### Scenario: No bar by default
- **WHEN** the page is opened without `bar` and `TOP_BAR` is not set
- **THEN** the dock shows and no bar shows

#### Scenario: No controls at all
- **WHEN** the page is opened with `?bar=none`
- **THEN** neither the bar nor the dock shows

#### Scenario: Switch from the bar
- **WHEN** the person clicks `Agent` in the bar
- **THEN** `PUT /api/control {"mode":"agent"}` is sent and the bar shows the agent mode

### Requirement: Top bar postMessage interface
The web client page SHALL accept messages from its parent window only. `{"type":"deskduet:get"}` SHALL be answered with `{"type":"deskduet:state","control":M,"agentPaused":B,"recording":B,"agentAction":A}`. `{"type":"deskduet:control","mode":M}` SHALL switch the mode as the bar does and be answered the same way. After a parent sent a message, every change of these values SHALL be posted to it, addressed to the origin of its last message and never to `*`.

#### Scenario: Host switches the mode
- **WHEN** the host page posts `{"type":"deskduet:control","mode":"agent"}` to the DeskDuet frame
- **THEN** the mode becomes `agent` and the host receives `deskduet:state` with `control` `agent`

#### Scenario: Host is told about a take over
- **WHEN** the host has asked for the state, the mode is `agent` and the person moves the mouse over the desktop
- **THEN** the host receives `deskduet:state` with `control` `person`
