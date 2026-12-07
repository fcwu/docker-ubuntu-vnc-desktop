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
The runtime SHALL start Xvfb on display `:1`, then the desktop session for the image flavor, then x11vnc on port 5900, and SHALL restart any of them that exits while the container is running. The flavor process sets are:
- `xfce4`: the Xfce session
- `gnome`: a system D-Bus daemon, then the GNOME session

#### Scenario: Desktop comes up
- **WHEN** the container starts with no environment variables
- **THEN** within 30 seconds a VNC client connected to port 5900 sees a 1024x768 desktop of the image flavor

#### Scenario: Crashed process restarts
- **WHEN** the x11vnc process is killed
- **THEN** a new x11vnc process accepts VNC connections within 15 seconds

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
`VNC_PASSWORD` SHALL make x11vnc require that password. `X11VNC_ARGS` SHALL be appended to the x11vnc command line, split with shell quoting rules. Without `VNC_PASSWORD` the VNC server SHALL accept connections without a password.

#### Scenario: VNC password
- **WHEN** the container starts with `VNC_PASSWORD=secret`
- **THEN** a VNC client on port 5900 must supply `secret` to connect, and the web client prompts for it

#### Scenario: Extra x11vnc arguments
- **WHEN** `X11VNC_ARGS="-multiptr -noxdamage"` is set
- **THEN** the running x11vnc command line ends with `-multiptr -noxdamage`

### Requirement: Screen resolution
`RESOLUTION=WxH` SHALL set a fixed screen size and disable automatic resizing by the web client. Without it the initial size SHALL be 1024x768 and the web client MAY resize it. Widths and heights outside 1..8192 SHALL be rejected at startup.

#### Scenario: Fixed resolution
- **WHEN** the container starts with `RESOLUTION=1920x1080`
- **THEN** the X screen is 1920x1080 and `/api/state` reports `fixedResolution: true`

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
For the `gnome` flavor the runtime SHALL start a system D-Bus daemon and the GNOME session as `USER` on display `:1`, without systemd or logind, and the session SHALL reach a running GNOME Shell without the "Oh no! Something has gone wrong" screen. Resizing through `/api/reset` SHALL restart the session at the new size.

#### Scenario: Start
- **WHEN** a `gnome` container starts
- **THEN** within 60 seconds `gnome-shell` is running, the container is healthy and the browser client shows the shell

#### Scenario: Resize
- **WHEN** the browser client opens in a 1272x902 viewport
- **THEN** the X screen becomes 1272x902 and GNOME Shell is running again at that size

#### Scenario: Non-root user
- **WHEN** a `gnome` container starts with `USER=doro PASSWORD=pw`
- **THEN** `gnome-shell` runs as `doro`
