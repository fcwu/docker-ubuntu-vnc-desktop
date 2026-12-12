## ADDED Requirements

### Requirement: Browser API at the root
When the agent API is on, `vncd` SHALL also serve `/json`, every path under `/json/` and every path under `/devtools/` as the Browser API serves the same path under `/api/browser/`, under `RELATIVE_URL_ROOT` like the other paths, with the same password, cross-site refusal and end of WebSocket with the session. JSON answers SHALL carry WebSocket URLs under `/api/browser/`. When the agent API is off these paths SHALL answer 404.

#### Scenario: Client that drops the path
- **WHEN** the container runs with no `WEB_PASSWORD` and `agent-browser --cdp http://localhost:6080 open https://example.com` runs
- **THEN** the page opens in the Chromium window on the desktop

#### Scenario: Password still required
- **WHEN** `WEB_PASSWORD` is set and a client requests `/json/version` with no credentials
- **THEN** the answer is 401 and nothing reaches Chromium

#### Scenario: Agent API off
- **WHEN** `AGENT_API=false` and a client requests `/json/version`
- **THEN** the answer is 404

### Requirement: Browser API password in the URL
The Browser API paths, under `/api/browser` and at the root, SHALL also accept the web password as the query parameter `token`, with the same rate limit as a password in a header. `vncd` SHALL remove `token` from the query before forwarding the request to Chromium. No other path SHALL accept `token`.

#### Scenario: agent-browser with a password
- **WHEN** `WEB_PASSWORD=secret` is set and `agent-browser --cdp "ws://localhost:6080/api/browser/devtools/browser/<id>?token=secret" open https://example.com` runs
- **THEN** the page opens in the Chromium window on the desktop

#### Scenario: Token kept from Chromium
- **WHEN** a client sends `PUT /api/browser/json/new?about:blank&token=secret`
- **THEN** Chromium gets `/json/new?about:blank`

#### Scenario: Other paths
- **WHEN** a client requests `/api/state?token=secret` with no other credentials
- **THEN** the answer is 401
