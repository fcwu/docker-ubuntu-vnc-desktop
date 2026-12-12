## MODIFIED Requirements

### Requirement: VNC options
`VNC_PASSWORD` SHALL protect only the VNC server on port 5900, for VNC viewers that connect there directly; the web client SHALL never ask for it. In the X11 flavors, `VNC_PASSWORD` SHALL make Xvnc require that password (VNC authentication, only its first 8 characters count), and `XVNC_ARGS` SHALL be appended to the Xvnc command line, split with shell quoting rules. In `gnome` on `ubuntu:26.04`, `VNC_PASSWORD` SHALL make the VNC server in `vncd` require that password with VNC authentication, only its first 8 characters counting, and `XVNC_ARGS` SHALL be ignored with a warning in the log. In the `labwc` flavor, `VNC_PASSWORD` SHALL make wayvnc require the desktop user's name and that password, and `XVNC_ARGS` SHALL be ignored with a warning in the log. Without `VNC_PASSWORD` the VNC server SHALL accept connections without a password. `X11VNC_ARGS` SHALL be ignored without a warning and SHALL NOT be passed to any program.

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
- **THEN** the desktop starts and no process gets `-multiptr`
