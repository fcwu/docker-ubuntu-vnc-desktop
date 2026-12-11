## MODIFIED Requirements

### Requirement: Web client
The gateway SHALL serve the web client on port 80 (`HTTP_PORT` overrides it). Opening `/` SHALL show the remote desktop in the browser and connect automatically, using the noVNC client against the `websockify` endpoint relative to the page path.

The web client SHALL NOT show noVNC's connect dialog, transition overlay, status popups or credentials dialog at any time. When the VNC connection drops or a connection attempt fails, the page SHALL connect again by itself, without a reload and without a click, waiting 1, 2 and 4 seconds before the first three attempts and 5 seconds before each later one, and SHALL keep trying until a connection succeeds; a successful connection SHALL reset the waits. When the noVNC frame itself fails to load, the page SHALL load it again. While `vncd` is unreachable, the page SHALL keep asking `/api/state` with the same waits and SHALL NOT give up, so that once it is back the desktop follows the window size again. When the web session has ended, the page SHALL show the login page.

#### Scenario: Open in a browser
- **WHEN** a browser opens `http://host:6080/` on a container published with `-p 6080:80`
- **THEN** the desktop is visible and responds to mouse and keyboard input

#### Scenario: Container restart without a web password
- **WHEN** the page is connected and the container is stopped for 20 seconds and started again
- **THEN** the page shows the desktop again without a click, at the size of the browser window, and no noVNC dialog, overlay or error message appears during the outage

#### Scenario: VNC server restart
- **WHEN** the page is connected and the VNC server process is killed, so that `vncd` restarts it
- **THEN** the page shows the desktop again without a click, and no noVNC dialog or overlay appears

#### Scenario: Session ended by a restart
- **WHEN** a web password is set, the page is connected, and the container is restarted
- **THEN** the page shows the login page

### Requirement: Floating dock
The web client SHALL replace noVNC's side control bar with a dock at the top center of the page. The dock SHALL show the connection state and screen size, and SHALL have controls for: sound (only while the WebRTC picture is shown), the on-screen keyboard (touch devices only), extra keys (Ctrl, Alt, Windows, Tab, Esc, Ctrl+Alt+Del), clipboard, fit desktop to window, full screen, settings, and pin. The settings popover SHALL have "Resize desktop with window", local scaling, quality and view only, and "Log out" when a web password is set; it SHALL NOT have "Disconnect". Each noVNC control SHALL act through noVNC's own button or setting, so its effect and stored value are the same as in noVNC. "Log out" SHALL end the session through `/api/logout` and show the login page.

While the page is not connected, the dock SHALL be shown, its state SHALL read "Connecting..." before the first connection and "Reconnecting..." after it, and the reason of the last failure, when noVNC reported one, SHALL be its tooltip.

The dock SHALL hide 2 seconds after the pointer leaves it and leave a handle at the top center of the page. It SHALL show again only when the pointer touches the handle or the handle is tapped; the pointer elsewhere along the top edge SHALL NOT show it. It SHALL stay shown while the pointer is over the dock or an open popover, including a pointer that came to rest on the dock while it was sliding in, and while a popover is open. The pin SHALL keep the dock shown and SHALL be remembered by the browser.

While sound is available and off, the sound control SHALL be highlighted, and a notice "Sound is off" with a "Turn sound on" action SHALL show at the bottom of the page once per page load, for 15 seconds or until the sound is turned on. Clicking a dock control SHALL NOT take keyboard focus from the desktop.

#### Scenario: Dock hides and comes back
- **WHEN** the page has connected and the pointer stays over the desktop for 2 seconds
- **THEN** the dock slides out and a handle remains at the top center; moving the pointer onto the handle shows the dock again, and moving it along the top edge away from the handle does not

#### Scenario: Pointer resting on the dock
- **WHEN** the pointer moves onto the dock while it slides in and then stops moving
- **THEN** the dock stays shown until the pointer leaves it

#### Scenario: Pinned dock
- **WHEN** the user pins the dock and reloads the page
- **THEN** the dock stays shown and does not hide

#### Scenario: Sound reminder
- **WHEN** a labwc container's page shows the WebRTC picture with the sound off
- **THEN** the sound control is highlighted and the "Sound is off" notice shows; clicking "Turn sound on" turns the sound on and removes the notice

#### Scenario: Settings through noVNC
- **WHEN** the user turns on view only in the dock's settings
- **THEN** noVNC's view only setting is on, the desktop ignores mouse and keyboard, and the setting survives a reload

#### Scenario: X11 image
- **WHEN** an `xfce4` container's page is open
- **THEN** the dock has no sound control and no sound notice shows

#### Scenario: Log out only with a password
- **WHEN** the container runs without a web password
- **THEN** the dock settings have no "Log out"

#### Scenario: Reconnecting
- **WHEN** the connection drops
- **THEN** the dock slides in with "Reconnecting..." and stays shown until the desktop is back
