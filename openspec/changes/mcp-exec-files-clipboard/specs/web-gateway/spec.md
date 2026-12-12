## ADDED Requirements

### Requirement: MCP command tool
The MCP endpoint SHALL offer a tool `exec` with arguments `command` (string, required) and `timeout_ms` (integer, default 30000, at most 600000). It SHALL run `sh -c <command>` as the desktop user, in a new session and process group, with the desktop user's home as working directory, no standard input, and the environment of the desktop's programs: `HOME`, `USER`, `XDG_RUNTIME_DIR`, `DISPLAY` and in the Wayland flavors `WAYLAND_DISPLAY` and the session bus. The result SHALL carry the exit code, stdout and stderr as text, each limited to its first 64 KiB with a flag that says whether it was cut, and whether the command timed out. When the shell has not exited by the timeout `vncd` SHALL kill its process group and return what it collected with `isError: true`. Once the shell exits the result SHALL be returned without waiting more than a short moment for output from processes it left in the background.

#### Scenario: Who runs the command
- **WHEN** the container runs with `USER=doro` and an MCP client calls `exec` with `{"command":"id -un; pwd"}`
- **THEN** the result has exit code 0 and stdout `doro\n/home/doro\n`

#### Scenario: Large output
- **WHEN** a command writes 100 KiB to stdout
- **THEN** stdout holds the first 64 KiB and is marked as truncated

#### Scenario: Timeout
- **WHEN** an MCP client calls `exec` with `{"command":"sleep 100","timeout_ms":500}`
- **THEN** the result comes back after about half a second with `isError: true`, marked as timed out, and the `sleep` process is gone

#### Scenario: Program left running
- **WHEN** an MCP client calls `exec` with `{"command":"mousepad &"}`
- **THEN** the result comes back at once and the window stays open

### Requirement: MCP file tools
The MCP endpoint SHALL offer `read_file {"path", "encoding"}` and `write_file {"path", "content", "encoding"}`, where `encoding` is `text` (UTF-8, the default) or `base64`. A relative `path` SHALL be taken from the desktop user's home. A path that is not inside the home, also after following symlinks, SHALL be refused. Files larger than 8 MiB SHALL be refused for reading and writing. `read_file` with `text` SHALL fail on content that is not UTF-8 and say to use `base64`. `write_file` SHALL create missing parent directories and replace an existing file. Files and directories SHALL be accessed with the desktop user's file system identity, so files it creates belong to that user and files that user cannot read or write are refused.

#### Scenario: Round trip
- **WHEN** an MCP client calls `write_file` with `{"path":"a/b.bin","content":"AAEC","encoding":"base64"}` and then `read_file` with `{"path":"a/b.bin","encoding":"base64"}`
- **THEN** the second result holds `AAEC` and `~/a/b.bin` belongs to the desktop user

#### Scenario: Outside the home
- **WHEN** an MCP client calls `read_file` with `{"path":"/etc/shadow"}`, or with a path in the home that is a symlink to `/etc/shadow`
- **THEN** the result has `isError: true` and nothing is read

### Requirement: MCP clipboard tools
The MCP endpoint SHALL offer `clipboard_get`, which returns the desktop clipboard as text, and `clipboard_set {"text"}`, which makes `text` the desktop clipboard in every flavor, as text pasted from a browser does, and shows it to connected browsers. Text over 1 MiB SHALL be refused.

#### Scenario: Set then paste on the desktop
- **WHEN** an MCP client calls `clipboard_set` with `{"text":"你好"}` and then a desktop program reads the clipboard, such as `wl-paste` on labwc or `xclip -o -selection clipboard` on X11
- **THEN** it reads `你好`

#### Scenario: Copied on the desktop
- **WHEN** a desktop program copies `hello` and an MCP client calls `clipboard_get`
- **THEN** the result is `hello`

### Requirement: Pause covers the desktop-changing MCP tools
While the user has paused the agent, `exec`, `write_file` and `clipboard_set` SHALL do nothing and answer the same tool error as the MCP input tools, starting with "Paused by the user". `read_file` and `clipboard_get` SHALL keep working, like screenshots and the window list.

#### Scenario: Paused
- **WHEN** the agent is paused and an MCP client calls `exec`, `write_file` or `clipboard_set`
- **THEN** the result has `isError: true`, its text starts with "Paused by the user", and the command does not run, the file is not written and the clipboard keeps its text

#### Scenario: Reading while paused
- **WHEN** the agent is paused and an MCP client calls `read_file` or `clipboard_get`
- **THEN** the result is the same as when not paused
