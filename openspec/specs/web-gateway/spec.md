# web-gateway Specification

## Purpose
Defines the HTTP and HTTPS interface of the container: the browser VNC client, the API it uses for health, state and resizing, the video stream with sound, and access control.

## Requirements

### Requirement: Web client
The gateway SHALL serve the web client on port 80 (`HTTP_PORT` overrides it). Opening `/` SHALL show the remote desktop in the browser and connect automatically, using the noVNC client against the `websockify` endpoint relative to the page path. If the VNC connection drops, the page SHALL reconnect without a reload.

#### Scenario: Open in a browser
- **WHEN** a browser opens `http://host:6080/` on a container published with `-p 6080:80`
- **THEN** the desktop is visible and responds to mouse and keyboard input

### Requirement: VNC over WebSocket
A WebSocket upgrade on any path ending in `/websockify` SHALL be bridged to the VNC server on 127.0.0.1:5900, passing binary frames both ways. The gateway SHALL select the `binary` subprotocol when the client offers it. Closing either side SHALL close the other.

#### Scenario: noVNC connects
- **WHEN** noVNC connects to `ws://host:6080/websockify`
- **THEN** it completes the RFB handshake with x11vnc

### Requirement: State API
`GET /api/state` SHALL return `{"code":200,"data":{"id":N,"width":W,"height":H,"config":{"fixedResolution":bool,"sizeChangedCount":C,"videoAvailable":bool}}}`, where `videoAvailable` is true when `ffmpeg` was found on `PATH` at startup. When the query parameter `id` is greater than or equal to the current state id, the request SHALL wait up to 30 seconds for a state change (health, size or restart) before answering. The query parameter `video=true` SHALL switch x11vnc into no-framebuffer mode and `video=false` back; without ffmpeg, `video=true` SHALL leave the framebuffer on.

#### Scenario: Long polling
- **WHEN** a client requests `/api/state?id=<current id>` and nothing changes
- **THEN** the response arrives after about 30 seconds with the same id

#### Scenario: Immediate answer for stale id
- **WHEN** a client requests `/api/state?id=-1`
- **THEN** the response arrives immediately

### Requirement: Health API
`GET /api/health` SHALL return status 200 with body `success` when every supervised program is running, and status 503 otherwise. The same endpoint SHALL be served without authentication on 127.0.0.1:6079 so the image health check works when `HTTP_PASSWORD` is set.

#### Scenario: Docker health
- **WHEN** the desktop has been up for 30 seconds
- **THEN** `docker inspect` reports the container health as `healthy`

### Requirement: Resize API
`GET /api/reset?w=W&h=H` SHALL change the screen size to WxH by restarting Xvfb, the desktop session and x11vnc, increment `sizeChangedCount`, wait up to 40 seconds for all programs to be running, and return `{"code":200}`; on timeout it SHALL return `{"code":500,"errorMessage":...}`. Without `w` and `h` it SHALL restart at the current size. Sizes outside 1..8192 SHALL return `{"code":400,...}`. `GET /resize` SHALL reset `sizeChangedCount` to 0 and redirect the browser to the client page, so the client resizes the screen to the window again.

#### Scenario: Adaptive resolution
- **WHEN** the web client opens in a 1400x900 browser viewport without `RESOLUTION`
- **THEN** the X screen becomes 1400x900 and the page shows the desktop at that size

#### Scenario: Re-fit after a window resize
- **WHEN** the user opens `/resize` after enlarging the browser window
- **THEN** the screen is resized to the new window size

### Requirement: Video mode with sound
`GET /api/live.flv` SHALL stream the screen as H.264 in FLV at 20 fps, with audio captured from the ALSA loopback device paired with `ALSADEV` (`hw:N,0` → `hw:N,1`, default `hw:2,1`) when `/dev/snd` exists. Opening the client with `?video` in the URL query or fragment SHALL play this stream instead of the VNC canvas while keyboard and mouse still go through VNC. The encoder SHALL stop when the client disconnects or stops reading the stream for 10 seconds. When ffmpeg is not installed, `/api/live.flv` SHALL return status 503 with a message naming the `VIDEO=true` build argument, and the client SHALL show the VNC view instead of the video.

#### Scenario: Video without a sound device
- **WHEN** `/api/live.flv` is requested on a container without `/dev/snd`
- **THEN** the response is a `video/x-flv` stream that contains video only

#### Scenario: Image without ffmpeg
- **WHEN** a browser opens `/?video` on an image built without `VIDEO=true`
- **THEN** the desktop is shown through VNC and `/api/live.flv` returns 503

#### Scenario: Encoder cleanup
- **WHEN** the browser tab playing the video is closed
- **THEN** no ffmpeg process remains 15 seconds later

### Requirement: HTTP basic authentication
When `HTTP_PASSWORD` is set, every request on the public HTTP and HTTPS ports, including WebSocket upgrades, SHALL require HTTP basic authentication with user name `USER` (default `root`) and that password, and SHALL answer 401 with a `WWW-Authenticate: Basic` header otherwise.

#### Scenario: Missing credentials
- **WHEN** `HTTP_PASSWORD=pw` is set and a request has no `Authorization` header
- **THEN** the response status is 401

#### Scenario: Valid credentials
- **WHEN** the request carries basic credentials `root:pw`
- **THEN** the page is served

### Requirement: HTTPS
When `SSL_PORT` is set and the certificate and key files exist (`/etc/nginx/ssl/nginx.crt` and `/etc/nginx/ssl/nginx.key`, overridable with `SSL_CERT` and `SSL_KEY`), the gateway SHALL serve the same content over TLS on `SSL_PORT` in addition to plain HTTP. When `SSL_PORT` is set and a file is missing, the gateway SHALL log a warning and serve plain HTTP only.

#### Scenario: Mounted certificate
- **WHEN** the container starts with `SSL_PORT=443` and a self-signed pair mounted at `/etc/nginx/ssl`
- **THEN** `https://host:<published port>/` serves the client and the VNC WebSocket uses `wss://`

### Requirement: Relative URL root
When `RELATIVE_URL_ROOT=prefix` is set, every path SHALL also be served under `/prefix/`, including the API and the WebSocket endpoint, so the container can sit behind a reverse proxy that forwards a sub-path unchanged.

#### Scenario: Sub-path deployment
- **WHEN** the container starts with `RELATIVE_URL_ROOT=approot` and a browser opens `/approot/`
- **THEN** the desktop is shown and the WebSocket connects to `/approot/websockify`

### Requirement: Fit-to-window button
The noVNC control bar of the web client SHALL have an icon button with the tooltip "Fit desktop to window", placed after the full screen button. Clicking it SHALL open a confirm dialog in noVNC's dialog style that shows the current screen size and the size of the browser's VNC view, and says that resizing restarts the desktop and that open windows will close and unsaved work will be lost. The dialog SHALL have a Resize button and a Cancel button; Cancel and Escape SHALL close it without sending a request, and Cancel SHALL have the initial focus. Resize SHALL make the client page send `GET api/reset?w=W&h=H` with the size of the VNC view and show "Resizing the desktop to WxH..." until the request returns. The client SHALL NOT reload the page or the noVNC frame afterwards: noVNC SHALL reconnect by itself and show the desktop at the new size. When `RESOLUTION` is set, the button SHALL be disabled and its tooltip SHALL say that the screen size is fixed by `RESOLUTION`. When noVNC is opened without the client page around it, the button SHALL be hidden. The dialog and tooltip strings SHALL go through noVNC's localization function.

#### Scenario: Cancel
- **WHEN** the user clicks the button and then Cancel
- **THEN** the dialog closes, no request is sent and the open windows stay

#### Scenario: Resize to the window
- **WHEN** the desktop is 1024x768, the browser's VNC view is 1400x900, and the user clicks the button and then Resize
- **THEN** `api/reset?w=1400&h=900` is sent, the desktop restarts at 1400x900, and noVNC reconnects and shows it without a page reload

#### Scenario: Fixed resolution
- **WHEN** the container runs with `RESOLUTION=1920x1080`
- **THEN** the button is disabled and its tooltip says the size is fixed by `RESOLUTION`
