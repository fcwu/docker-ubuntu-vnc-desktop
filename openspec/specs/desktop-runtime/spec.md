# desktop-runtime Specification

## Purpose
Defines how the container starts, prepares the desktop user, keeps the X server, desktop session and VNC server running, and shuts them down, all configured through environment variables.

## Requirements

### Requirement: Single entrypoint process
The container entrypoint SHALL be one process that runs as PID 1, reaps every exited child including orphaned descendants, and stays in the foreground until the container is stopped. `/startup.sh` SHALL exec the same entrypoint so images that override the entrypoint with `/startup.sh` keep working.

#### Scenario: Orphaned processes are reaped
- **WHEN** a desktop application double-forks and its intermediate parent exits
- **THEN** no `<defunct>` process remains in `ps` output after the grandchild exits

#### Scenario: Legacy entrypoint path
- **WHEN** the container is started with `--entrypoint /startup.sh`
- **THEN** the desktop starts the same way as with the default entrypoint

### Requirement: Supervised desktop process set
The runtime SHALL start TigerVNC `Xvnc` as the X server on display `:1` and the VNC server on port 5900, then the desktop session for the image flavor, and SHALL restart any of them that exits while the container is running. The flavor process sets are:
- `xfce4`: the Xfce session
- `gnome`: a system D-Bus daemon, then the GNOME session

#### Scenario: Desktop comes up
- **WHEN** the container starts with no environment variables
- **THEN** within 30 seconds a VNC client connected to port 5900 sees a 1024x768 desktop of the image flavor

#### Scenario: Crashed process restarts
- **WHEN** the desktop session process is killed
- **THEN** the session runs again within 15 seconds and a VNC client on port 5900 sees it

### Requirement: Desktop user
When `USER` is set to a name other than `root`, the runtime SHALL create that account if missing (home `/home/$USER`, shell `/bin/bash`, groups `adm` and `sudo`), set its password to `PASSWORD` (default `ubuntu`), copy the default desktop settings from `/root` without overwriting existing files, and run the window manager and desktop session as that user. When `USER` is unset or `root`, the desktop runs as root with home `/root`. Restarting the container SHALL NOT fail because the account already exists.

#### Scenario: Custom user
- **WHEN** the container starts with `USER=doro PASSWORD=pw`
- **THEN** the desktop processes run as `doro`, `HOME` is `/home/doro`, and `su doro` accepts `pw`

#### Scenario: Container restart with existing user
- **WHEN** a container created with `USER=doro` is stopped and started again
- **THEN** the desktop starts and the home directory content is preserved

#### Scenario: Invalid user name
- **WHEN** `USER` contains characters outside `[a-z0-9_-]` or starts with a digit or dash
- **THEN** the container exits with a non-zero status and an error message naming `USER`

### Requirement: VNC options
`VNC_PASSWORD` SHALL make Xvnc require that password (VNC authentication, only its first 8 characters count). `XVNC_ARGS` SHALL be appended to the Xvnc command line, split with shell quoting rules. Without `VNC_PASSWORD` the VNC server SHALL accept connections without a password. When `X11VNC_ARGS` is set, the runtime SHALL log a warning that names `XVNC_ARGS` and SHALL NOT pass its value to any program.

#### Scenario: VNC password
- **WHEN** the container starts with `VNC_PASSWORD=secret`
- **THEN** a VNC client on port 5900 must supply `secret` to connect, and the web client prompts for it

#### Scenario: Extra Xvnc arguments
- **WHEN** `XVNC_ARGS="-ZlibLevel 1 -CompareFB 0"` is set
- **THEN** the running Xvnc command line ends with `-ZlibLevel 1 -CompareFB 0`

#### Scenario: Extra x11vnc arguments
- **WHEN** `X11VNC_ARGS="-multiptr"` is set
- **THEN** the desktop starts, the log warns that `X11VNC_ARGS` is ignored and names `XVNC_ARGS`, and no process gets `-multiptr`

### Requirement: Screen resolution
`RESOLUTION=WxH` SHALL set a fixed screen size and disable automatic resizing by the web client. Without it the initial size SHALL be 1024x768 and the web client MAY resize it. Widths and heights outside 1..8192 SHALL be rejected at startup. A resize SHALL change the size of the running X screen through RANDR, keeping the desktop session, its windows and VNC connections; only when that fails SHALL the runtime restart the X group at the new size. VNC clients SHALL NOT be able to change the screen size themselves.

#### Scenario: Fixed resolution
- **WHEN** the container starts with `RESOLUTION=1920x1080`
- **THEN** the X screen is 1920x1080 and `/api/state` reports `fixedResolution: true`

#### Scenario: Windows stay open
- **WHEN** a terminal window is open and the screen is resized from 1024x768 to 1600x900 and then to 900x600
- **THEN** the same terminal window exists after each resize and the Xfce panel spans the new width

### Requirement: Secrets are not inherited
`PASSWORD`, `VNC_PASSWORD` and `HTTP_PASSWORD` SHALL NOT appear in the environment of any process started by the runtime.

#### Scenario: Desktop shell environment
- **WHEN** the container runs with all three variables set and a terminal is opened on the desktop
- **THEN** `env` in that terminal lists none of the three variables

### Requirement: Extra supervised programs
The runtime SHALL read `[program:<name>]` sections from `/etc/supervisor/conf.d/*.conf` and supervise each program with the keys `command`, `user`, `directory`, `environment`, `priority` and `autostart`. These programs SHALL get `DISPLAY=:1`. Unknown keys SHALL be ignored with a warning.

#### Scenario: Mounted program definition
- **WHEN** a file `/etc/supervisor/conf.d/clock.conf` contains `[program:clock]` with `command=/usr/bin/xclock`
- **THEN** an xclock window appears on the desktop and is restarted if it is closed

### Requirement: Graceful shutdown
On SIGTERM or SIGINT the runtime SHALL stop all supervised programs, sending SIGTERM to each process group and SIGKILL to groups still alive after 5 seconds, and then exit with status 0.

#### Scenario: docker stop
- **WHEN** `docker stop` is run on a running container
- **THEN** the container exits within 10 seconds with exit code 0

### Requirement: GNOME session
For the `gnome` flavor the runtime SHALL start a system D-Bus daemon and the GNOME session as `USER` on display `:1`, without systemd or logind, and the session SHALL reach a running GNOME Shell without the "Oh no! Something has gone wrong" screen. Resizing through `/api/reset` SHALL change the size of the running session: GNOME Shell keeps running with its windows, and the top bar and the dock move to the new size.

#### Scenario: Start
- **WHEN** a `gnome` container starts
- **THEN** within 60 seconds `gnome-shell` is running, the container is healthy and the browser client shows the shell

#### Scenario: Resize
- **WHEN** the browser client opens in a 1272x902 viewport
- **THEN** the X screen becomes 1272x902 and the same `gnome-shell` process keeps running at that size

#### Scenario: Non-root user
- **WHEN** a `gnome` container starts with `USER=doro PASSWORD=pw`
- **THEN** `gnome-shell` runs as `doro`

### Requirement: Clipboard bridge
`vncd` SHALL connect to the X display `:1` and keep the gateway's clipboard text in sync with the X `CLIPBOARD` selection. When another X client takes `CLIPBOARD`, `vncd` SHALL read it as `UTF8_STRING`, or as `STRING` decoded as Latin-1 when the owner does not offer `UTF8_STRING`, including `INCR` transfers, and publish it to the gateway. When the gateway receives text from a browser, `vncd` SHALL take ownership of `CLIPBOARD` and `PRIMARY` and serve the text for the targets `TARGETS`, `UTF8_STRING`, `STRING`, `TEXT` and `text/plain;charset=utf-8`. When the X server restarts (for example when `/api/reset` falls back to restarting the X group), `vncd` SHALL reconnect within a few seconds. Xvnc handles the clipboard for VNC viewers on port 5900 itself.

#### Scenario: Desktop copy reaches the gateway
- **WHEN** a desktop application copies `複製 copy` to `CLIPBOARD`
- **THEN** clients of `/api/clipboard` receive `{"text":"複製 copy","initial":false}`

#### Scenario: Browser text is pasteable in the desktop
- **WHEN** the gateway receives `{"text":"貼上 paste"}`
- **THEN** `xclip -o -selection clipboard -t UTF8_STRING` and `xclip -o -selection primary` on `:1` both print `貼上 paste`

#### Scenario: Desktop restart
- **WHEN** the X server restarts and a desktop application then copies `重啟` to `CLIPBOARD`
- **THEN** clients of `/api/clipboard` receive `重啟`

### Requirement: UTF-8 locale
The desktop session and the programs it starts SHALL run with `LANG=C.UTF-8` unless the container is started with its own `LANG`, in which case that value SHALL be used.

#### Scenario: Default locale
- **WHEN** a container starts without `LANG`
- **THEN** `locale` in the desktop terminal reports `LANG=C.UTF-8`

#### Scenario: GNOME Terminal opens
- **WHEN** the Terminal icon in the dock of a `gnome` container is clicked
- **THEN** a GNOME Terminal window opens

#### Scenario: Own locale
- **WHEN** a container starts with `-e LANG=zh_TW.UTF-8` on an image that has that locale
- **THEN** the desktop session runs with `LANG=zh_TW.UTF-8`

### Requirement: X agent
`vncd` SHALL read the screen and inject input on the X display `:1` without external tools. Screenshots SHALL come from the root window. Pointer and keyboard input SHALL use the XTEST extension. Text SHALL be typed with the keycodes of the current keyboard map where they exist; characters without a keycode SHALL be typed through a spare keycode bound temporarily to their keysym, which SHALL be cleared again after the text is typed. Concurrent requests SHALL be performed one after another, never interleaved. After `/api/reset` restarts the X server, the next request SHALL work without restarting `vncd`.

#### Scenario: Keyboard map restored
- **WHEN** a client types `測試` and the request completes
- **THEN** `xmodmap -pke` on `:1` prints the same map as before the request

#### Scenario: After reset
- **WHEN** `/api/reset` restarts the desktop and a client then requests `/api/screenshot`
- **THEN** the response is a PNG of the new screen size
