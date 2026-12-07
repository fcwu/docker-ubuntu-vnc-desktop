## MODIFIED Requirements

### Requirement: VNC over WebSocket
A WebSocket upgrade on any path ending in `/websockify` SHALL be bridged to the VNC server on 127.0.0.1:5900, passing binary frames both ways. The gateway SHALL select the `binary` subprotocol when the client offers it. Closing either side SHALL close the other.

#### Scenario: noVNC connects
- **WHEN** noVNC connects to `ws://host:6080/websockify`
- **THEN** it completes the RFB handshake with Xvnc

### Requirement: State API
`GET /api/state` SHALL return `{"code":200,"data":{"id":N,"width":W,"height":H,"config":{"fixedResolution":bool,"sizeChangedCount":C,"videoAvailable":bool}}}`, where `videoAvailable` is true when `ffmpeg` was found on `PATH` at startup. When the query parameter `id` is greater than or equal to the current state id, the request SHALL wait up to 30 seconds for a state change (health, size or restart) before answering. The query parameter `video` SHALL be accepted and ignored.

#### Scenario: Long polling
- **WHEN** a client requests `/api/state?id=<current id>` and nothing changes
- **THEN** the response arrives after about 30 seconds with the same id

#### Scenario: Immediate answer for stale id
- **WHEN** a client requests `/api/state?id=-1`
- **THEN** the response arrives immediately

### Requirement: Resize API
`GET /api/reset?w=W&h=H` SHALL change the screen size to WxH without restarting the desktop: it sets the size of the running X screen through RANDR, checks that the screen has that size and sets it again when the desktop changed it back, at most 3 times. If the size is still wrong or RANDR fails, it SHALL restart the X group (Xvnc and the desktop session) at WxH instead. It SHALL increment `sizeChangedCount`, wait up to 40 seconds for all programs to be running, and return `{"code":200}`; on timeout it SHALL return `{"code":500,"errorMessage":...}`. Without `w` and `h` it SHALL restart the X group at the current size. Sizes outside 1..8192 SHALL return `{"code":400,...}`. `GET /resize` SHALL reset `sizeChangedCount` to 0 and redirect the browser to the client page, so the client resizes the screen to the window again.

#### Scenario: Adaptive resolution
- **WHEN** the web client opens in a 1400x900 browser viewport without `RESOLUTION`
- **THEN** the X screen becomes 1400x900 and the page shows the desktop at that size

#### Scenario: Re-fit after a window resize
- **WHEN** the user opens `/resize` after enlarging the browser window
- **THEN** the screen is resized to the new window size

#### Scenario: Live resize keeps the connection
- **WHEN** noVNC is connected, a terminal window is open, and `api/reset?w=1600&h=900` is called
- **THEN** noVNC shows a 1600x900 desktop over the same connection, without a disconnect, and the terminal window is still open

#### Scenario: Fallback restart
- **WHEN** the RANDR resize fails
- **THEN** the X group restarts at the requested size and the response is `{"code":200}`

## REMOVED Requirements

### Requirement: Fit-to-window button
**Reason**: The button no longer restarts the desktop, so it needs no confirm dialog or warning.
**Migration**: Replaced by "Live fit-to-window button", which resizes at once and keeps the windows.

## ADDED Requirements

### Requirement: Live fit-to-window button
The noVNC control bar of the web client SHALL have an icon button with the tooltip "Fit desktop to window", placed after the full screen button. Clicking it SHALL make the client page send `GET api/reset?w=W&h=H` with the size of the VNC view and show "Resizing the desktop to WxH..." until the request returns, without asking for confirmation. The client SHALL NOT reload the page or the noVNC frame afterwards: noVNC keeps its connection and shows the desktop at the new size with its windows. When `RESOLUTION` is set, the button SHALL be disabled and its tooltip SHALL say that the screen size is fixed by `RESOLUTION`. When noVNC is opened without the client page around it, the button SHALL be hidden. The tooltip strings SHALL go through noVNC's localization function.

#### Scenario: Resize to the window
- **WHEN** the desktop is 1024x768 with a terminal window open, the browser's VNC view is 1400x900, and the user clicks the button
- **THEN** `api/reset?w=1400&h=900` is sent, the desktop becomes 1400x900, the terminal window is still open, and noVNC shows it without reconnecting or reloading

#### Scenario: Fixed resolution
- **WHEN** the container runs with `RESOLUTION=1920x1080`
- **THEN** the button is disabled and its tooltip says the size is fixed by `RESOLUTION`
