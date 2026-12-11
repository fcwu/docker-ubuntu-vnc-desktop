## MODIFIED Requirements

### Requirement: VNC options
`VNC_PASSWORD` SHALL protect only the VNC server on port 5900, for VNC viewers that connect there directly; the web client SHALL never ask for it. In the X11 flavors, `VNC_PASSWORD` SHALL make Xvnc require that password (VNC authentication, only its first 8 characters count), and `XVNC_ARGS` SHALL be appended to the Xvnc command line, split with shell quoting rules. In `gnome` on `ubuntu:26.04`, `VNC_PASSWORD` SHALL make the VNC server in `vncd` require that password with VNC authentication, only its first 8 characters counting, and `XVNC_ARGS` SHALL be ignored with a warning in the log. In the `labwc` flavor, `VNC_PASSWORD` SHALL make wayvnc require the desktop user's name and that password, and `XVNC_ARGS` SHALL be ignored with a warning in the log. Without `VNC_PASSWORD` the VNC server SHALL accept connections without a password. When `X11VNC_ARGS` is set, the runtime SHALL log a warning that names `XVNC_ARGS` and SHALL NOT pass its value to any program.

#### Scenario: VNC password
- **WHEN** an `xfce4` container starts with `VNC_PASSWORD=secret`
- **THEN** a VNC client on port 5900 must supply `secret` to connect, and the web client connects without asking for it

#### Scenario: VNC password on GNOME on Wayland
- **WHEN** a `gnome` container on `ubuntu:26.04` starts with `VNC_PASSWORD=secret`
- **THEN** TigerVNC's `vncviewer` on port 5900 asks only for a password and connects with `secret`, and a wrong password is refused

#### Scenario: VNC password on Wayland
- **WHEN** a `labwc` container starts with `USER=doro` and `VNC_PASSWORD=secret`
- **THEN** a VNC viewer on port 5900 that supports Apple Remote Desktop authentication connects with `doro` and `secret`

#### Scenario: Extra Xvnc arguments
- **WHEN** `XVNC_ARGS="-ZlibLevel 1 -CompareFB 0"` is set
- **THEN** the running Xvnc command line ends with `-ZlibLevel 1 -CompareFB 0`

#### Scenario: Extra x11vnc arguments
- **WHEN** `X11VNC_ARGS="-multiptr"` is set
- **THEN** the desktop starts, the log warns that `X11VNC_ARGS` is ignored and names `XVNC_ARGS`, and no process gets `-multiptr`

### Requirement: Secrets are not inherited
`PASSWORD`, `VNC_PASSWORD`, `WEB_PASSWORD` and `HTTP_PASSWORD` SHALL NOT appear in the environment of any process started by the runtime.

#### Scenario: Desktop shell environment
- **WHEN** the container runs with all four variables set and a terminal is opened on the desktop
- **THEN** `env` in that terminal lists none of the four variables
