## ADDED Requirements

### Requirement: Floating dock
The web client SHALL replace noVNC's side control bar with a dock at the top center of the page. The dock SHALL show the connection state and screen size, and SHALL have controls for: sound (only while the WebRTC picture is shown), the on-screen keyboard (touch devices only), extra keys (Ctrl, Alt, Windows, Tab, Esc, Ctrl+Alt+Del), clipboard, fit desktop to window, full screen, settings, and pin. The settings popover SHALL have "Resize desktop with window", local scaling, quality, view only and disconnect. Each control SHALL act through noVNC's own button or setting, so its effect and stored value are the same as in noVNC.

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

## MODIFIED Requirements

### Requirement: Live fit-to-window button
The dock of the web client SHALL have an icon button with the tooltip "Fit desktop to window", placed before the full screen button. Clicking it SHALL make the client page send `GET api/reset?w=W&h=H` with the size of the VNC view and show "Resizing the desktop to WxH..." until the request returns, without asking for confirmation. The client SHALL NOT reload the page or the noVNC frame afterwards: noVNC keeps its connection and shows the desktop at the new size with its windows. When `RESOLUTION` is set, the button SHALL be disabled and its tooltip SHALL say that the screen size is fixed by `RESOLUTION`. When noVNC is opened without the client page around it, the button SHALL be hidden. The tooltip strings SHALL go through noVNC's localization function.

#### Scenario: Resize to the window
- **WHEN** the desktop is 1024x768 with a terminal window open, the browser's VNC view is 1400x900, and the user clicks the button
- **THEN** `api/reset?w=1400&h=900` is sent, the desktop becomes 1400x900, the terminal window is still open, and noVNC shows it without reconnecting or reloading

#### Scenario: Fixed resolution
- **WHEN** the container runs with `RESOLUTION=1920x1080`
- **THEN** the button is disabled and its tooltip says the size is fixed by `RESOLUTION`
