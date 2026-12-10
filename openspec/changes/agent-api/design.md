## Context

`vncd` serves the web client and API with axum and already keeps a blocking x11rb connection to `:1` on its own thread for the clipboard. Xvnc (TigerVNC) supports XTEST and XFIXES. Both desktop flavors (Xfce and GNOME on X11) are EWMH window managers that maintain `_NET_CLIENT_LIST` and `_NET_ACTIVE_WINDOW`.

## Goals / Non-Goals

**Goals:**
- An agent can see the screen, click, drag, scroll, press key combinations and type UTF-8 text, Chinese included, through plain HTTP or MCP.
- The X specifics stay in one module behind `screenshot`, `run_actions` and `windows`, so a Wayland backend can replace it.
- Parsing and validation (actions, key names, keysyms, scaling, MCP messages) are unit-tested without X; the X module is tested against Xvfb.

**Non-Goals:** see the proposal.

## Decisions

### Short-lived X connections on the blocking pool
Each request opens its own `RustConnection` in `tokio::task::spawn_blocking`, does its work and closes it. A connection to a local socket takes well under a millisecond, and this avoids a shared connection that has to recover after `/api/reset` restarts the X server. Requests are serialized with a mutex so two agents cannot interleave key presses.

### Screenshot
`GetImage` of the root window in `ZPixmap`. Xvnc's default visual is 24-bit TrueColor with 32 bits per pixel; the module reads the masks from the visual and the byte order from the setup, so other formats work too, and fails with an error for depths it does not know. The pixels are scaled down with a box filter when `max_width`/`max_height` ask for it (agents usually want at most about 1280 pixels across) and written as RGB PNG with the `png` crate. The response says the real screen size in headers and the MCP result says it in text, so the agent knows how to map coordinates. Coordinates in input actions are always screen pixels.

### Input with XTEST
`xtest_fake_input` for motion, buttons and keys. Key names follow `xdotool` (`ctrl+shift+t`, `Return`, `Page_Down`, `super`), because agents trained on computer-use already emit those. Single characters map to keysyms (Latin-1 code points directly, others as `0x01000000 + code point`).

Text is typed per character: if a keycode already produces the keysym in column 0 or 1 (column 1 with Shift), that keycode is used. Otherwise the module borrows a keycode without symbols, binds it to the keysym with `ChangeKeyboardMapping`, waits briefly so clients pick up the `MappingNotify`, presses it and moves on, reusing borrowed keycodes round-robin. At the end of the call it waits again and clears the borrowed keycodes. This is what `xdotool type` does and works with Xvnc's XKB.

Alternative considered: put the text on the clipboard and press Ctrl+V. Terminals want Ctrl+Shift+V, some fields block paste, and it overwrites the user's clipboard.

### HTTP API
- `GET /api/screenshot?max_width=W&max_height=H` → `image/png`, headers `X-Screen-Width`/`X-Screen-Height`.
- `POST /api/input` with `{"actions":[...]}`; each action is one of `move`, `click` (`button`, `count`), `down`/`up`, `drag` (`from`, `to`; the pointer walks the line in steps of about 20 px, 8 to 50 motions, because window managers start a move only after several motions with the button held), `scroll` (`dx`, `dy` in wheel clicks), `key` (`keys`), `type` (`text`), `wait` (`ms`, at most 10 s). The whole list is validated before anything runs; at most 100 actions and 10,000 characters of text per request.
- `GET /api/windows` → `{"code":200,"data":{"active":id,"windows":[{"id","title","class","x","y","width","height"}]}}`.

### MCP endpoint
`POST /api/mcp` implements the Streamable HTTP transport without sessions: every POST carries one JSON-RPC message and gets an `application/json` reply (202 for notifications). `GET` answers 405, as the transport allows for servers that do not stream. Methods: `initialize`, `ping`, `tools/list`, `tools/call`. Tools: `screenshot` (image content plus the screen size as text), `click`, `move`, `drag`, `scroll`, `key`, `type`, `list_windows`. The tool schemas mirror the HTTP actions, and both paths call the same `run_actions`.

The path is under `/api/` so `RELATIVE_URL_ROOT` and `HTTP_PASSWORD` apply without new rewriting rules. MCP clients that support headers (Claude Code `--header`) send Basic credentials.

### Opt-in and browser protection
`AGENT_API=true` turns the endpoints on; otherwise they answer 404. VNC already gives full control of the desktop, so the API adds no new power, but it does make that power reachable with a plain HTTP request, so it is opt-in. To stop a web page in the user's browser from driving the desktop:
- requests with an `Origin` header whose host differs from the `Host` header are refused with 403;
- `POST` bodies must be `application/json`, which a cross-site page cannot send without a CORS preflight that `vncd` never approves.

## Risks / Trade-offs

- [Borrowed keycodes and slow clients] A client that processes the key event after the mapping is cleared sees the wrong symbol → wait 20 ms after binding and 100 ms before clearing; long texts go through more keycodes before reuse.
- [DNS rebinding] A rebinding attack makes `Origin` and `Host` agree → the same exposure already exists for `/websockify`; README says to set `HTTP_PASSWORD` whenever the port is reachable from a browser.
- [GNOME] mutter is the window manager and also publishes `_NET_CLIENT_LIST`; no difference expected, verified on both flavors before release.
