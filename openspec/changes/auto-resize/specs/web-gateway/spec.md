## ADDED Requirements

### Requirement: Resize with the browser window
When the browser window of the client page changes size, the client SHALL send `GET api/reset?w=W&h=H` with the size of the VNC view once the size has not changed for 500 ms, if all of these hold: automatic resize is on, `RESOLUTION` is not set, noVNC is connected, the page is visible, and W x H differs from the screen size the client last asked for or saw. It SHALL NOT reload the page or the noVNC frame, and SHALL NOT show the "Resizing the desktop" message for an automatic resize; a failure SHALL be shown as with the button. At most one resize request SHALL run at a time; a size change during a request SHALL be applied after it returns. When a hidden page becomes visible at a new size, the client SHALL resize then.

noVNC's Settings panel SHALL have a toggle "Resize desktop with window", on by default. The client SHALL keep the choice in the browser's local storage and apply it to later page loads. Turning it on SHALL resize to the current view at once when the sizes differ. When `RESOLUTION` is set, the toggle SHALL be disabled. The label SHALL go through noVNC's localization function. The "Fit desktop to window" button SHALL keep working with the toggle on or off.

#### Scenario: Desktop follows the window
- **WHEN** the toggle is on, the desktop is 1400x900 and the user makes the browser window smaller so the VNC view is 1200x800
- **THEN** about half a second after the window stops changing, the desktop becomes 1200x800 over the same noVNC connection

#### Scenario: Toggle off
- **WHEN** the user turns the toggle off and resizes the browser window
- **THEN** the desktop keeps its size, and after a page reload the toggle is still off

#### Scenario: Fixed resolution
- **WHEN** the container runs with `RESOLUTION=1920x1080` and the browser window changes size
- **THEN** no resize request is sent and the toggle is disabled
