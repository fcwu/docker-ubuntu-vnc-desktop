## 1. X agent

- [x] 1.1 Action model and validation (`move`, `click`, `down`, `up`, `drag`, `scroll`, `key`, `type`, `wait`, limits); verify unit tests for valid lists, unknown actions, out-of-screen coordinates and limits
- [x] 1.2 Key names (xdotool syntax, modifiers, aliases) and character keysyms; verify unit tests
- [x] 1.3 Pixel conversion from `ZPixmap` with visual masks, box-filter scaling and PNG encoding; verify unit tests for 32 bpp BGRX and scale sizes
- [x] 1.4 X functions `screenshot`, `run_actions` (XTEST, borrowed keycodes restored), `windows` (EWMH); verify against Xvfb `:1` with a test client window that records the events and with the keyboard map before and after typing `測試`

## 2. Gateway

- [x] 2.1 `AGENT_API` config; verify unit tests
- [x] 2.2 `/api/screenshot`, `/api/input`, `/api/windows` with the agent guard (404 when off, Origin check, JSON content type, auth, `RELATIVE_URL_ROOT`); verify in-process tests with a fake agent
- [x] 2.3 MCP endpoint: `initialize`, `ping`, `tools/list`, `tools/call`, notifications, errors; verify in-process tests
- [ ] 2.4 Verify `cargo build --release` for musl succeeds (glibc release builds; the musl target was not installable in the authoring environment, CI covers it)

## 3. Docs and checks

- [x] 3.1 README agent API section with `claude mcp add`; ARCHITECTURE API table
- [x] 3.2 Verify the MCP endpoint end to end against Xvfb with a real MCP client handshake
- [x] 3.3 `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` pass; `openspec validate agent-api` passes
- [ ] 3.4 Verify in the built image on xfce4 and gnome flavors (needs Docker; not possible in the authoring environment)
