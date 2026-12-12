## Why

An agent that only has the MCP server has to open a terminal, type a command key by key and read the output from a screenshot. Running a command, reading or writing a file and using the clipboard are common desktop tasks that deserve direct tools. Issue #365.

## What Changes

- New MCP tool `exec {"command", "timeout_ms"}`: runs `sh -c` as the desktop user in their home with the desktop's environment (the display, `XDG_RUNTIME_DIR`, the session bus), returns the exit code, stdout and stderr each capped at 64 KiB with a flag when cut, and kills the process group on timeout.
- New MCP tools `read_file` and `write_file`: a file in the desktop user's home, as text or base64, at most 8 MiB. Paths outside the home, also through symlinks, are refused. File access runs with the desktop user's file system identity, so written files belong to that user and nothing the user cannot reach is read or written.
- New MCP tools `clipboard_get` and `clipboard_set`: the desktop clipboard as text, through the clipboard bridge the web client already uses, on X11 and Wayland.
- The tools live behind the agent API and the web password like the other MCP tools. While the user has paused the agent, `exec`, `write_file` and `clipboard_set` answer "Paused by the user" like the input tools; `read_file` and `clipboard_get` keep working. HTTP endpoints are out of scope.
- README: the new tools next to the other MCP tools.

## Capabilities

### New Capabilities

### Modified Capabilities
- `web-gateway`: MCP tools for commands, files and the clipboard.

## Impact

- `vncd/src/mcp.rs`: new tools; `handle` also gets the configuration and the clipboard hub.
- New `vncd/src/exec.rs` and `vncd/src/homefs.rs`; `programs.rs` builds the command's environment; `clipboard.rs` gets an `Agent` origin that the X, Wayland and GNOME bridges put on the desktop.
- `exec` gives no more power than the desktop's own terminal, which the agent can already drive. `AGENT_API=false` turns it off with the rest of the agent API.
