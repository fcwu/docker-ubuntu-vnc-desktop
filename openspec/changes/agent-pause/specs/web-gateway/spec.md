## ADDED Requirements

### Requirement: Agent activity in the state API
`GET /api/state` SHALL carry `data.agentPaused` (bool) and `data.agentAction`, which is `null` until an agent acts and then `{"seq":N,"text":T,"x":X,"y":Y,"click":bool,"agoMs":MS}`. `seq` SHALL grow with every recorded action, `text` SHALL be a short English summary of the last action in the request (typed text SHALL be summarized as a character count, never shown), `x` and `y` SHALL be the agent's last known pointer position in screen pixels or `null` when no agent action has placed the pointer, `click` SHALL be true when the request pressed a mouse button, and `agoMs` SHALL be the milliseconds since the action. Actions from `/api/input`, the MCP input tools and agent calls to `/api/type` SHALL be recorded once they succeed. A recorded action and a change of `agentPaused` SHALL end a waiting long poll.

#### Scenario: Click shows up in the state
- **WHEN** an agent posts `{"actions":[{"type":"click","x":512,"y":300}]}` to `/api/input` while a page waits on `/api/state`
- **THEN** the long poll answers at once with `agentAction.x` 512, `agentAction.y` 300, `agentAction.click` true and a `text` naming the click

#### Scenario: Typed text stays hidden
- **WHEN** an agent types `hunter2` through `/api/input`
- **THEN** `agentAction.text` says 7 characters were typed and does not contain `hunter2`

### Requirement: Agent pause API
`POST /api/agent/pause` with `{"paused": bool}` SHALL set the pause for all agents and answer `{"code":200,"data":{"agentPaused":bool}}`. It SHALL be served whether or not `AGENT_API` is enabled, SHALL be subject to the web password and `RELATIVE_URL_ROOT`, SHALL refuse with 403 a request whose `Sec-Fetch-Site` is neither `same-origin` nor `none`, with 415 a body that is not `application/json`, and with 400 a body without a boolean `paused`. The pause SHALL live in memory and SHALL be off when vncd starts.

While paused, `POST /api/input`, `POST /api/type` without the header `X-Vncd-Client: page`, and the MCP tools `click`, `move`, `drag`, `scroll`, `key` and `type` SHALL do nothing. The HTTP endpoints SHALL answer `423` with `{"code":423,"errorMessage":"Paused by the user"}`, and the MCP tools SHALL return a result with `isError: true` whose text starts with `Paused by the user`. `/api/screenshot`, `/api/windows` and the MCP tools `screenshot` and `list_windows` SHALL keep working.

#### Scenario: Paused input
- **WHEN** the person pauses the agent and an agent posts a click to `/api/input`
- **THEN** the response is 423 with `Paused by the user` and nothing is clicked

#### Scenario: Paused MCP tool
- **WHEN** the agent is paused and an MCP client calls `click`
- **THEN** the result has `isError: true` with text starting `Paused by the user`, and nothing is clicked

#### Scenario: Screenshots while paused
- **WHEN** the agent is paused and an agent requests `/api/screenshot`
- **THEN** the response is 200 with a PNG

#### Scenario: Person types while paused
- **WHEN** the agent is paused and the web client's input method bridge posts to `/api/type` with `X-Vncd-Client: page`
- **THEN** the text is typed

#### Scenario: Resume
- **WHEN** the person resumes and the agent posts the click again
- **THEN** the response is 200 and the click is performed

### Requirement: Agent activity in the web client
The web client SHALL draw the agent's pointer over the desktop at `agentAction.x`/`y`, scaled to the shown desktop, while the last action is less than 10 seconds old, and a ripple of about half a second at the pointer for each new action with `click` true. The pointer and ripple SHALL NOT take mouse events. The dock status SHALL read "Agent working" with the last action's text while the last action is less than 10 seconds old, and "Agent paused" while paused. The dock SHALL show a "Pause agent" control once an agent has acted or while paused, and a "Resume" control in its place while paused; both SHALL use `/api/agent/pause`.

The dock settings SHALL have "Pause agent when I take over", off by default and remembered by the browser. When it is on, the agent is not paused and an agent acted in the last 30 seconds, the person's pointer movement, click, scroll or key press on the desktop SHALL pause the agent. After a resume, only a newer agent action SHALL let the person's input pause it again.

#### Scenario: Watching the agent click
- **WHEN** an agent clicks at 512, 300 through `/api/input` while the page is open
- **THEN** the page shows the agent pointer and a ripple at that spot and the dock reads "Agent working" with the click

#### Scenario: Pause and resume from the dock
- **WHEN** the person clicks "Pause agent" in the dock
- **THEN** the dock reads "Agent paused", shows "Resume", and agent input gets 423 until "Resume" is clicked

#### Scenario: Take over
- **WHEN** "Pause agent when I take over" is on, an agent clicked 5 seconds ago, and the person moves the mouse over the desktop
- **THEN** the agent is paused and the dock reads "Agent paused"

#### Scenario: Take over off by default
- **WHEN** the setting was never changed and the person moves the mouse while an agent works
- **THEN** the agent is not paused
