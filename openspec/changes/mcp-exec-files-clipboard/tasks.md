## 1. exec

- [x] 1.1 Tests: exit code, stdout and stderr, cap with truncation flag, timeout kills the group, runs in home with the desktop environment, background job does not hold the result
- [x] 1.2 `programs.rs`: the spec of a command run for the agent; `exec.rs`: run it with caps and timeout
- [x] 1.3 `mcp.rs`: `exec` tool

## 2. Files

- [x] 2.1 Tests: text and base64 round trip, size cap, relative path in home, absolute path and `..` outside home refused, symlink out of home refused, written file owned by the desktop user
- [x] 2.2 `homefs.rs`: path check and file access under the desktop user's file system identity
- [x] 2.3 `mcp.rs`: `read_file` and `write_file` tools

## 3. Clipboard

- [x] 3.1 Tests: `clipboard_set` publishes to the hub with the agent origin, `clipboard_get` returns the hub text
- [x] 3.2 `clipboard.rs` `Origin::Agent`; the X, Wayland and GNOME bridges own the selection for it
- [x] 3.3 `mcp.rs`: `clipboard_get` and `clipboard_set` tools
- [x] 3.4 `cargo fmt`, `clippy -D warnings`, `cargo test`

## 4. Docs and check

- [x] 4.1 README.md and README.zh-TW.md: the new MCP tools
- [x] 4.2 Image check on xfce4 and labwc through `/api/mcp`: `exec id`, a display command, file round trip with owner, clipboard set then read on the desktop
