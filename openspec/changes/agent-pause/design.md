## Context

Agent input enters vncd in three places: `api_input` and `api_type` in `web.rs`, and the input tools in `mcp.rs`. The web client learns about server state from the `/api/state` long poll. The dock (`vncd-dock.js`) runs inside the noVNC frame, where it can see the noVNC canvas.

## Goals / Non-Goals

**Goals:** show the agent's pointer, clicks and last action; let the person pause and resume all agents; keep screenshots working while paused.

**Non-Goals:** per-agent pause, an action history (issue #362 builds a recording log separately), pausing the CDP Browser API, persisting pause across restarts.

## Decisions

- **One in-memory `Activity` in `AppState`.** It holds the pause flag, the last pointer position and the last action (sequence number, short text, whether it clicked, when). `describe()` turns a list of `Action`s into that summary and is a pure function with unit tests. It does not share code with #362 so both can land in any order.
- **Typed text is not shown.** The dock reads "Typed 12 characters", not the text, because agents type passwords too.
- **`agoMs` instead of a timestamp.** `/api/state` reports how long ago the last action was, so the page needs no clock agreement with the container. The page re-evaluates "working" locally every 300 ms; "working" means the last action was under 10 seconds ago.
- **The page's `/api/type` is told apart by a header.** The input method bridge sends `X-Vncd-Client: page`. Anything else is treated as an agent while paused. Pause is a courtesy between the person and their own agent, not a security boundary: the agent holds the same password and could resume itself.
- **MCP takes a gate.** `mcp::handle` gets an `InputGate` (implemented by `AppState`) to check the pause and record actions, so the MCP module stays testable with a stub.
- **Pause API outside `agent_guard`.** `POST /api/agent/pause` must work with `AGENT_API` off (agent `/api/type` still exists then) and from a page behind a reverse proxy, so it uses the `/api/type` guard: `Sec-Fetch-Site` and JSON content type.
- **Take over is opt-in and time-boxed.** With the setting on, a person's input pauses only when an agent acted in the last 30 seconds, so using the desktop alone never shows "Agent paused".

## Risks / Trade-offs

- An agent that waits more than 30 seconds between actions is not paused by the take-over setting. The "Pause agent" button still works.
- Every agent action ends the `/api/state` long poll for every open page. Polls answer at once and start again; actions are human-paced, so the load is small.
