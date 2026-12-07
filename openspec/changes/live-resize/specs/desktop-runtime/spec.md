## MODIFIED Requirements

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
