## Why

AI agents that operate a computer (Claude computer use, OpenAI's computer-using agent, browser and test automation agents) need three things from a desktop: a screenshot, a way to move the pointer and type, and some idea of which windows are open. Today the only way into the container is RFB over `/websockify`, so every agent has to bundle a VNC client, or the user has to install `xdotool` and `scrot` into the image and reach them through `docker exec`. `vncd` already holds an X connection for the clipboard, so it can offer these operations directly and make the image a ready-made desktop for agents with one `docker run`.

## What Changes

- `vncd` gets an X agent module that talks to the display `:1` with x11rb:
  - takes a screenshot of the root window and encodes it as PNG, optionally scaled down;
  - injects pointer and keyboard input with the XTEST extension, including text outside the keyboard map such as Chinese, through a spare keycode the way `xdotool type` does;
  - lists the top-level windows from `_NET_CLIENT_LIST` with title, class, geometry and which one is active.
- The gateway adds `GET /api/screenshot`, `POST /api/input`, `GET /api/windows` and an MCP endpoint `POST /api/mcp` (Streamable HTTP transport, stateless) with tools for the same operations.
- The endpoints are off unless `AGENT_API=true`. They sit behind `HTTP_PASSWORD` and `RELATIVE_URL_ROOT` like the other API paths, and reject cross-site browser requests.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-gateway`: adds the agent HTTP API and the MCP endpoint.
- `desktop-runtime`: adds the X agent (screenshot, input injection, window list).

## Non-goals

- Recording and replaying sessions. That is a follow-up once agents use the API.
- Wayland. The module keeps the X specifics behind three functions, so a Wayland backend can replace it later without changing the HTTP or MCP surface.
- Multiple pointers or several agents driving one desktop at once.

## Impact

- Code: new `vncd/src/agent.rs` (X-independent model), `vncd/src/xagent.rs` and `vncd/src/mcp.rs`, an `agent` field in `AppState`, routes in `vncd/src/web.rs`, `AGENT_API` in `vncd/src/config.rs`.
- Dependencies: x11rb feature `xtest`; the `png` crate (pure Rust), so the binary stays static.
- Image: Xvnc already provides XTEST; no new packages.
- Docs: README section on the agent API and how to add the MCP server to Claude Code; ARCHITECTURE API table.
