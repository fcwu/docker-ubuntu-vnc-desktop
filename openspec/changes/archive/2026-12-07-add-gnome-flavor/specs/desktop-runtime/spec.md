## MODIFIED Requirements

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

## REMOVED Requirements

### Requirement: Window manager arguments
**Reason**: It only extended the openbox command line of the removed `lxde` flavor.
**Migration**: Put a `.desktop` file in `~/.config/autostart` of the desktop user, or run the command as an extra supervised program.

## ADDED Requirements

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
