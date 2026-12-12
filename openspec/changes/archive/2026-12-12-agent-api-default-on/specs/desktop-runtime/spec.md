## MODIFIED Requirements

### Requirement: Browser DevTools port
When the agent API is on, which it is unless `AGENT_API` is `false`, Chromium started on the desktop by any means (desktop menu, dock, terminal, or `vncd` for the Browser API) SHALL listen for the Chrome DevTools Protocol on 127.0.0.1:9222 and on no other address. When `AGENT_API` is `false`, Chromium SHALL start without a DevTools port. The runtime SHALL tell the Chromium wrapper through `DESKDUET_BROWSER_API=1` in the environment of the desktop session and of the extra supervised programs, and SHALL NOT set it when `AGENT_API` is `false`.

#### Scenario: Browser from the desktop menu
- **WHEN** the container runs without `AGENT_API` and the user starts Chromium from the desktop menu
- **THEN** `curl -s 127.0.0.1:9222/json/version` in a desktop terminal returns Chromium's version JSON, and nothing listens on port 9222 on the container's other addresses

#### Scenario: Agent API off
- **WHEN** the container runs with `AGENT_API=false` and the user starts Chromium
- **THEN** nothing listens on port 9222
