## REMOVED Requirements

### Requirement: Agent API switch
**Reason**: The agent API is now on by default; replaced by "Agent API on by default".
**Migration**: Set `AGENT_API=false` to keep the agent endpoints off.

## ADDED Requirements

### Requirement: Agent API on by default
The agent endpoints `/api/screenshot`, `/api/input`, `/api/windows` and `/api/mcp` SHALL be served unless `AGENT_API` is `false` (also `0` or `no`); when it is, they SHALL answer 404. They SHALL be subject to `HTTP_PASSWORD` and `RELATIVE_URL_ROOT` like the other API paths. A request whose `Origin` header names a host other than the `Host` header SHALL be refused with 403, and a `POST` whose `Content-Type` is not `application/json` SHALL be refused with 415.

#### Scenario: Enabled by default
- **WHEN** the container runs without `AGENT_API` and a client requests `/api/screenshot`
- **THEN** the response is a PNG of the screen

#### Scenario: Turned off
- **WHEN** the container runs with `AGENT_API=false` and a client requests `/api/screenshot`
- **THEN** the response is 404

#### Scenario: Cross-site request
- **WHEN** the agent API is on and a request to `/api/input` from `http://localhost:6080` carries `Origin: https://evil.example`
- **THEN** the response is 403 and no input is sent to the desktop

#### Scenario: Authentication
- **WHEN** the agent API is on, `HTTP_PASSWORD` is set and a client posts to `/api/mcp` without credentials
- **THEN** the response is 401

## MODIFIED Requirements

### Requirement: Warning when the web side is open
When no web password is set, `vncd` SHALL log a warning at start that the web page and API need no password. When the agent API is also on, the warning SHALL say that anyone who reaches the port can control the desktop through the agent API, and SHALL name `WEB_PASSWORD`.

#### Scenario: Agent API without a password
- **WHEN** the container starts with no `AGENT_API` setting and no web password
- **THEN** the log has a warning that names `WEB_PASSWORD` and says agents can control the desktop without a password

#### Scenario: Agent API off without a password
- **WHEN** the container starts with `AGENT_API=false` and no web password
- **THEN** the log has a warning that the web page and API need no password

### Requirement: Browser API
`vncd` SHALL serve every path under `/api/browser/` as a proxy to Chromium's DevTools endpoint on 127.0.0.1:9222, with the `/api/browser` prefix removed: plain HTTP requests (such as `GET /api/browser/json/version` and `PUT /api/browser/json/new`) and WebSocket upgrades (such as `/api/browser/devtools/browser/<id>`). The proxy SHALL send Chromium `Host: 127.0.0.1:9222`, no `Origin` header and none of the client's `Authorization` or `Cookie` headers. In JSON answers it SHALL rewrite every `ws://127.0.0.1:9222/` URL to the same path under `/api/browser/` on the host, scheme and `RELATIVE_URL_ROOT` the client used, with `wss` when the request carries `X-Forwarded-Proto: https`.

When nothing accepts connections on 127.0.0.1:9222, `vncd` SHALL start Chromium as the desktop user on the desktop, wait until the port accepts connections, and then answer the request. Only one start SHALL run at a time. If the port does not open within 15 seconds, the answer SHALL be 503 with a message saying that Chromium did not open its DevTools port.

`/api/browser` SHALL be served only when the agent API is on and SHALL answer 404 otherwise. It SHALL require the web password like the other API paths and refuse requests whose `Origin` names another host with 403. A WebSocket opened with a web session SHALL be closed when that session ends.

#### Scenario: Discovery through the web port
- **WHEN** `WEB_PASSWORD=secret`, Chromium runs with CDP, and a client requests `http://localhost:6080/api/browser/json/version` with `Authorization: Bearer secret`
- **THEN** the answer is Chromium's version JSON, and its `webSocketDebuggerUrl` starts with `ws://localhost:6080/api/browser/devtools/browser/`

#### Scenario: Playwright MCP drives the desktop browser
- **WHEN** Playwright MCP runs with `--cdp-endpoint http://localhost:6080/api/browser` and `--cdp-header "Authorization: Bearer secret"` and is asked to open `https://example.com`
- **THEN** the page opens in the Chromium window on the desktop, visible over VNC, and the tool returns an accessibility snapshot of it

#### Scenario: Chromium not running
- **WHEN** the agent API is on, no Chromium runs, and a client requests `/api/browser/json/version`
- **THEN** a Chromium window appears on the desktop and the answer is the version JSON

#### Scenario: Without the agent API
- **WHEN** the container runs with `AGENT_API=false` and a client requests `/api/browser/json/version`
- **THEN** the answer is 404 and no Chromium is started

#### Scenario: Without the password
- **WHEN** `WEB_PASSWORD` is set and a client requests `/api/browser/json/version` with no credentials
- **THEN** the answer is 401 and nothing reaches Chromium

#### Scenario: Behind a reverse proxy with a URL root
- **WHEN** `RELATIVE_URL_ROOT=desk` and a TLS proxy forwards `https://example.com/desk/api/browser/json/list` with `X-Forwarded-Proto: https`
- **THEN** every `webSocketDebuggerUrl` in the answer starts with `wss://example.com/desk/api/browser/devtools/page/`
