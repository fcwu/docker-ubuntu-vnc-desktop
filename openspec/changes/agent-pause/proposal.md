## Why

The person watching the desktop cannot tell what an agent is doing, and cannot stop it without ending the agent's session. Issue #363 asks for the "duet" part of DeskDuet: show the agent's input on the page and let the person pause it.

## What Changes

- vncd keeps the agent's last action and pointer position in memory and reports them in `GET /api/state` as `agentAction`, next to a new `agentPaused` flag. Each agent action and each pause change ends the long poll.
- `POST /api/agent/pause` with `{"paused": bool}` pauses or resumes every agent. It is guarded like `/api/type` and served whether or not `AGENT_API` is on.
- While paused, `/api/input`, agent calls to `/api/type` and the MCP input tools (`click`, `move`, `drag`, `scroll`, `key`, `type`) answer `423 Locked` with "Paused by the user"; MCP returns it as a tool error. `/api/screenshot`, `/api/windows`, the MCP `screenshot` and `list_windows` tools keep working. The web client's own input method bridge marks its `/api/type` calls with `X-Vncd-Client: page` and is not paused.
- The web client draws the agent's pointer over the desktop and a short ripple where it clicks. The dock shows "Agent working" with the last action, and "Pause agent" / "Resume" buttons.
- A dock setting, off by default, pauses the agent when the person moves the mouse, clicks, scrolls or types on the desktop while an agent has acted in the last 30 seconds.

## Capabilities

### New Capabilities

### Modified Capabilities
- `web-gateway`: agent activity and pause in the state API, the pause API, 423 for paused agent input, the dock's agent controls and the pointer overlay.

## Impact

- `vncd/src/activity.rs` (new), `vncd/src/state.rs`, `vncd/src/web.rs`, `vncd/src/mcp.rs`.
- `frontend/static/vncd-dock.js` (agent status, buttons, setting, overlay), `frontend/static/vncd-hook.js` (header on `/api/type`).
- README.md and README.zh-TW.md: a line on watching and pausing the agent.
- The Browser API (`/api/browser`, CDP) is not paused by this change.
