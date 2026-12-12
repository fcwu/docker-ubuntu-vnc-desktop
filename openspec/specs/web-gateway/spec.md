# web-gateway Specification

## Purpose
Defines the HTTP and HTTPS interface of the container: the browser VNC client, the API it uses for health, state and resizing, the WebRTC stream with sound on Wayland, and access control.

## Requirements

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

### Requirement: VNC over WebSocket
A WebSocket upgrade on any path ending in `/websockify` SHALL be bridged to the VNC server on 127.0.0.1:5900. The gateway SHALL select the `binary` subprotocol when the client offers it. The gateway SHALL complete the RFB security handshake with the VNC server itself: it SHALL use the None security type when the server offers it, otherwise VNC authentication with `VNC_PASSWORD`, otherwise Apple Remote Desktop authentication with the desktop user's name and `VNC_PASSWORD`. To the browser it SHALL offer RFB 3.8 with only the None security type, and after both handshakes it SHALL pass binary frames both ways unchanged. When the handshake with the VNC server fails, the gateway SHALL send the browser an RFB security failure with a reason and close the connection. Closing either side SHALL close the other.

#### Scenario: noVNC connects
- **WHEN** noVNC connects to `ws://host:6080/websockify`
- **THEN** it completes the RFB handshake and shows the desktop

#### Scenario: No VNC password prompt in the browser
- **WHEN** the container runs with `VNC_PASSWORD=secret` in the `xfce4`, `labwc` or `gnome` flavor and the web client connects
- **THEN** the desktop shows without noVNC asking for a password or a user name

### Requirement: State API
`GET /api/state` SHALL return `{"code":200,"data":{"id":N,"width":W,"height":H,"config":{"fixedResolution":bool,"sizeChangedCount":C,"webrtcAvailable":bool,"webPassword":bool}}}`, where `webrtcAvailable` is true in the Wayland flavors (`labwc`, and `gnome` on `ubuntu:26.04`) when the WebRTC UDP socket is bound, and `webPassword` is true when a web password is set. `config` SHALL NOT carry `videoAvailable` or `vncUsername`. When the query parameter `id` is greater than or equal to the current state id, the request SHALL wait up to 30 seconds for a state change (health, size or restart) before answering. The query parameter `video` SHALL be accepted and ignored.

#### Scenario: Long polling
- **WHEN** a client requests `/api/state?id=<current id>` and nothing changes
- **THEN** the response arrives after about 30 seconds with the same id

#### Scenario: Immediate answer for stale id
- **WHEN** a client requests `/api/state?id=-1`
- **THEN** the response arrives immediately

#### Scenario: WebRTC flag
- **WHEN** a client requests `/api/state?id=-1` from a `labwc` container or a `gnome` container on `ubuntu:26.04`
- **THEN** `config.webrtcAvailable` is `true` and `config` has no `videoAvailable`

#### Scenario: Password-only login on labwc
- **WHEN** a `labwc` container runs with `VNC_PASSWORD` and a browser opens the web client
- **THEN** the web client connects without asking for a user name or a password, and `config` has no `vncUsername`

### Requirement: Health API
`GET /api/health` SHALL return status 200 with body `success` when every supervised program is running, and status 503 otherwise. The same endpoint SHALL be served without authentication on 127.0.0.1:6079 so the image health check works when a web password is set.

#### Scenario: Docker health
- **WHEN** the desktop has been up for 30 seconds
- **THEN** `docker inspect` reports the container health as `healthy`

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

### Requirement: Relative URL root
When `RELATIVE_URL_ROOT=prefix` is set, every path SHALL also be served under `/prefix/`, including the API and the WebSocket endpoint, so the container can sit behind a reverse proxy that forwards a sub-path unchanged.

#### Scenario: Sub-path deployment
- **WHEN** the container starts with `RELATIVE_URL_ROOT=approot` and a browser opens `/approot/`
- **THEN** the desktop is shown and the WebSocket connects to `/approot/websockify`

### Requirement: Clipboard channel
A WebSocket upgrade on `/api/clipboard` SHALL carry the desktop clipboard as UTF-8 text in JSON text frames. On connect the gateway SHALL send `{"text": T, "initial": true}` with the current desktop clipboard text (empty when there is none). When the desktop clipboard changes, it SHALL send `{"text": T, "initial": false}` to every connected client except the one the change came from. A client message `{"text": T}` SHALL set the desktop clipboard to `T`. Text larger than 1 MiB of UTF-8 and malformed messages SHALL be ignored without closing the connection. The endpoint SHALL be subject to the web password and `RELATIVE_URL_ROOT` like the other API paths.

#### Scenario: Initial text
- **WHEN** the desktop clipboard holds `你好` and a client connects to `/api/clipboard`
- **THEN** the first message is `{"text":"你好","initial":true}`

#### Scenario: Browser sets the clipboard
- **WHEN** a client sends `{"text":"中文 hello"}`
- **THEN** the desktop clipboard holds `中文 hello` and every other connected client receives `{"text":"中文 hello","initial":false}`

#### Scenario: Oversized text
- **WHEN** a client sends text larger than 1 MiB
- **THEN** the desktop clipboard is unchanged and the connection stays open

#### Scenario: Authentication
- **WHEN** `WEB_PASSWORD` is set and a client opens `/api/clipboard` without credentials
- **THEN** the upgrade is refused with 401

### Requirement: Web client clipboard sync
The web client SHALL exchange clipboard text with the desktop only through `/api/clipboard`, never through the RFB cut-text messages, so text outside Latin-1 survives both ways. When the async Clipboard API is available (a secure context: HTTPS or `localhost`):
- when the VNC view gains focus, the client SHALL read the browser clipboard and send it if it differs from the text last synced with the desktop;
- when the desktop clipboard changes, the client SHALL write the text to the browser clipboard, at once if the page has focus or else on the next focus, in which case it SHALL NOT read the browser clipboard on that focus;
- the initial text SHALL NOT be written to the browser clipboard.
In every context the noVNC clipboard panel SHALL show the latest desktop text, and editing it SHALL set the desktop clipboard.

#### Scenario: Copy in the desktop, paste in the browser
- **WHEN** the user selects `桌面 desktop` in a desktop application and presses Ctrl+C in Chrome on `http://localhost:6080/`
- **THEN** the browser clipboard holds `桌面 desktop` and pasting into a page outside the VNC view shows it unchanged

#### Scenario: Copy in the browser, paste in the desktop
- **WHEN** the user copies `瀏覽器 browser` outside the VNC view, clicks into the VNC view and presses Ctrl+V in a desktop text editor
- **THEN** the editor shows `瀏覽器 browser`

#### Scenario: Insecure context
- **WHEN** the page is opened over plain HTTP on a host other than `localhost`
- **THEN** typing `中文` into the noVNC clipboard panel sets the desktop clipboard to `中文`, and desktop copies appear in the panel

### Requirement: Reverse proxy
The gateway SHALL work behind a reverse proxy that terminates TLS and forwards requests, including WebSocket upgrades, to `HTTP_PORT` over plain HTTP. The web client SHALL derive the WebSocket scheme, host, port and path from the page URL, so that a page loaded over `https://` connects to `wss://` on the same origin. Together with `RELATIVE_URL_ROOT`, the gateway SHALL work when the proxy forwards a sub-path unchanged.

#### Scenario: Caddy with an internal certificate
- **WHEN** Caddy with `tls internal` proxies `https://localhost:8443/` to the container's HTTP port and Chrome opens that URL
- **THEN** the desktop is shown, noVNC connects over `wss://localhost:8443/websockify`, and the clipboard syncs both ways

#### Scenario: Sub-path behind a proxy
- **WHEN** a proxy forwards `https://example.test/desk/` unchanged to a container started with `RELATIVE_URL_ROOT=desk`
- **THEN** the desktop is shown and the WebSocket connects to `wss://example.test/desk/websockify`

### Requirement: Live fit-to-window button
The dock of the web client SHALL have an icon button with the tooltip "Fit desktop to window", placed before the full screen button. Clicking it SHALL make the client page send `GET api/reset?w=W&h=H` with the size of the VNC view and show "Resizing the desktop to WxH..." until the request returns, without asking for confirmation. The client SHALL NOT reload the page or the noVNC frame afterwards: noVNC keeps its connection and shows the desktop at the new size with its windows. When `RESOLUTION` is set, the button SHALL be disabled and its tooltip SHALL say that the screen size is fixed by `RESOLUTION`. When noVNC is opened without the client page around it, the button SHALL be hidden. The tooltip strings SHALL go through noVNC's localization function.

#### Scenario: Resize to the window
- **WHEN** the desktop is 1024x768 with a terminal window open, the browser's VNC view is 1400x900, and the user clicks the button
- **THEN** `api/reset?w=1400&h=900` is sent, the desktop becomes 1400x900, the terminal window is still open, and noVNC shows it without reconnecting or reloading

#### Scenario: Fixed resolution
- **WHEN** the container runs with `RESOLUTION=1920x1080`
- **THEN** the button is disabled and its tooltip says the size is fixed by `RESOLUTION`

### Requirement: Text input API
`POST /api/type` with a JSON body `{"text": T}` SHALL type `T` into the desktop's focused window as key presses, including characters that are not on the desktop keyboard map such as Chinese. It SHALL respond 200 once every character has been typed. The endpoint SHALL be served whether or not `AGENT_API` is enabled. It SHALL be subject to the web password and `RELATIVE_URL_ROOT` like the other API paths, SHALL refuse with 403 a request whose `Sec-Fetch-Site` is neither `same-origin` nor `none`, without comparing `Origin` with `Host`, and SHALL refuse a body that is not `application/json` with 415. A body that is not valid JSON, has no string `text`, or holds more than 4096 characters SHALL be refused with 400 without typing anything. Typing any number of distinct characters SHALL NOT exhaust the desktop keyboard map.

#### Scenario: Chinese text
- **WHEN** a desktop text editor has focus and a client posts `{"text":"中文輸入"}` to `/api/type`
- **THEN** the response is 200 and the editor shows `中文輸入`

#### Scenario: Many distinct characters
- **WHEN** a client posts 200 different CJK characters, one request per character
- **THEN** every request returns 200 and the editor shows all 200 characters in order

#### Scenario: Agent API disabled
- **WHEN** `AGENT_API` is not set and a client posts `{"text":"a"}` to `/api/type`
- **THEN** the response is 200

#### Scenario: Cross-site request
- **WHEN** a request to `/api/type` carries `Sec-Fetch-Site: cross-site`
- **THEN** the response is 403 and nothing is typed

#### Scenario: Behind a reverse proxy
- **WHEN** the page is served as `https://desk.example/`, the proxy forwards with `Host: localhost:6080`, and the page posts to `/api/type` with `Sec-Fetch-Site: same-origin`
- **THEN** the response is 200

#### Scenario: Too long
- **WHEN** a client posts a `text` of 4097 characters
- **THEN** the response is 400 and nothing is typed

### Requirement: Web client input method bridge
On devices without touch input, the web client SHALL let the browser's own input method type into the desktop. Key presses that are not part of an input method composition SHALL reach the desktop over RFB as before, including shortcuts with Ctrl, Alt or Cmd. While the input method composes, the client SHALL show the composition text and the browser's candidate window near the last pointer position in the view, and SHALL NOT send the composing keys to the desktop. Text the input method commits SHALL be sent to `/api/type`. Key events that arrive while committed text is being typed SHALL be sent after it, in the order they were pressed. In view-only mode the client SHALL send nothing.

#### Scenario: Cangjie on macOS
- **WHEN** the macOS Cangjie input method is active, a desktop text editor has focus, and the user types the radicals `日` `十` (keys A and J) and Space in the VNC view
- **THEN** the editor shows `早`, and no Latin letters of the radicals appear in it

#### Scenario: Keys without an input method
- **WHEN** the macOS ABC input source is active and the user types `ls -la` and Return in a desktop terminal
- **THEN** the terminal receives the same key events as before this change

#### Scenario: Order after a commit
- **WHEN** the user commits `中` with the input method and presses Space immediately after
- **THEN** the editor shows `中 ` with the space after the character

#### Scenario: View-only
- **WHEN** the view is in view-only mode and the user commits text with the input method
- **THEN** nothing is sent to `/api/type`

### Requirement: Screenshot API
`GET /api/screenshot` SHALL return the current screen as `image/png` with headers `X-Screen-Width` and `X-Screen-Height` holding the screen size. With `max_width` and/or `max_height` the image SHALL be scaled down, keeping the aspect ratio, to fit those bounds; it SHALL never be scaled up.

#### Scenario: Scaled screenshot
- **WHEN** the screen is 1920x1080 and a client requests `/api/screenshot?max_width=1280`
- **THEN** the response is a 1280x720 PNG with `X-Screen-Width: 1920` and `X-Screen-Height: 1080`

### Requirement: Input API
`POST /api/input` SHALL accept `{"actions": [...]}` and perform the actions in order. Supported actions: `move` (`x`, `y`), `click` (optional `x`, `y`, `button` of `left`, `middle` or `right`, `count`), `down` and `up` (`button`), `drag` (`from`, `to` as `[x, y]`; the pointer SHALL pass through intermediate points with the button held, so window managers and toolkits recognise the drag), `scroll` (optional `x`, `y`, `dx`, `dy` in wheel clicks), `key` (`keys` in xdotool syntax such as `ctrl+shift+t`), `type` (`text`), `wait` (`ms` up to 10000). Coordinates are screen pixels. The gateway SHALL validate the whole list before performing any action and answer 400 with an error message for unknown actions, unknown key names, coordinates outside the screen, more than 100 actions or more than 10000 characters of text.

#### Scenario: Type Chinese text
- **WHEN** a text editor has focus and a client posts `{"actions":[{"type":"type","text":"中文 hello"}]}`
- **THEN** the editor shows `中文 hello`

#### Scenario: Invalid list
- **WHEN** a client posts a `click` followed by `{"type":"key","keys":"ctrl+nosuchkey"}`
- **THEN** the response is 400 naming `nosuchkey` and the click is not performed

### Requirement: Window list API
`GET /api/windows` SHALL return `{"code":200,"data":{"active":A,"windows":[...]}}` with one entry per window in the window manager's `_NET_CLIENT_LIST`: `id`, `title` (UTF-8), `class`, and `x`, `y`, `width`, `height` in screen pixels. `active` is the id of `_NET_ACTIVE_WINDOW` or `null`.

#### Scenario: Open terminal
- **WHEN** a terminal titled `終端機` is open and focused
- **THEN** `windows` contains an entry with title `終端機` and `active` is its id

### Requirement: MCP endpoint
`POST /api/mcp` SHALL implement the MCP Streamable HTTP transport without sessions: each request carries one JSON-RPC 2.0 message; requests get an `application/json` response, notifications get 202 with no body, and `GET` gets 405. It SHALL support `initialize`, `ping`, `tools/list` and `tools/call` with the tools `screenshot`, `click`, `move`, `drag`, `scroll`, `key`, `type` and `list_windows`, which behave like the HTTP API. `screenshot` SHALL return an image content item and a text item with the screen size. Tool failures SHALL be returned as results with `isError: true`; unknown methods as JSON-RPC error -32601.

#### Scenario: Tool discovery
- **WHEN** an MCP client sends `initialize` and then `tools/list`
- **THEN** the result lists the eight tools with JSON Schema input schemas

#### Scenario: Screenshot tool
- **WHEN** an MCP client calls `screenshot` with `{"max_width":1024}`
- **THEN** the result holds a PNG image at most 1024 pixels wide and the text `screen 1920x1080` for a 1920x1080 screen

### Requirement: File upload API
`POST /api/upload?name=N` SHALL store the request body as a file in the desktop user's home directory and return `{"code":200,"data":{"name":S}}`, where `S` is the stored file name. When a file named `N` exists, the gateway SHALL store the body under the first free name of the form `stem (k).ext` (k = 1, 2, ...) and SHALL never overwrite an existing file. The file SHALL appear under its final name only after the whole body was received, owned by the desktop user with mode 0644. The request SHALL be refused with 400 when `N` is missing, empty, `.` or `..`, contains `/` or NUL, or is longer than 255 bytes; with 415 when `Content-Type` is not `application/octet-stream`; and with 403 when a `Sec-Fetch-Site` header is present and is neither `same-origin` nor `none`. The body size SHALL not be limited by the gateway. The endpoint SHALL be subject to the web password and `RELATIVE_URL_ROOT` like the other API paths.

#### Scenario: Upload into the home directory
- **WHEN** `USER=doro` and a client posts `hello` with `name=notes.txt`
- **THEN** `/home/doro/notes.txt` contains `hello`, is owned by `doro`, and the response names `notes.txt`

#### Scenario: Name taken
- **WHEN** `/home/doro/notes.txt` exists and a client posts with `name=notes.txt`
- **THEN** the body is stored as `/home/doro/notes (1).txt` and `notes.txt` is unchanged

#### Scenario: Path in the name
- **WHEN** a client posts with `name=../etc/passwd`
- **THEN** the response is 400 and no file is written

#### Scenario: Cross-site form
- **WHEN** a page on another site posts a form to `/api/upload`
- **THEN** the response is 415 or 403 and no file is written

### Requirement: Web client file drop
Dropping files from the local file manager onto the VNC view SHALL upload each file to `/api/upload`, one after another. While files are dragged over the view, the client SHALL show an overlay saying the files go to the home directory. During an upload the noVNC status bar SHALL show the file name and the percentage; afterwards it SHALL show the stored names or the error. Folders in a drop SHALL be skipped with a message naming them.

#### Scenario: Drop from Finder
- **WHEN** the user drags `report.pdf` from Finder onto the desktop in the browser
- **THEN** `report.pdf` appears in the desktop user's home directory and the status bar says it was saved there

### Requirement: WebRTC streaming
In the Wayland flavors (`labwc`, and `gnome` on `ubuntu:26.04`) `vncd` SHALL stream the screen as H.264 and the `vncd` sink as Opus to browsers over WebRTC. All peers SHALL share one UDP port, `WEBRTC_PORT` (default 8443). The ICE candidate SHALL use `WEBRTC_HOST` when set, and otherwise the host of the signaling request, resolved when it is a name. Encoders SHALL run only while at least one peer is connected and SHALL stop within 10 seconds after the last peer leaves. A new peer SHALL receive a decodable picture within 3 seconds after the connection is up. When the screen size changes, peers SHALL receive the new size without reconnecting. When the UDP port cannot be bound, `vncd` SHALL log a warning and report `webrtcAvailable: false`, and the desktop SHALL keep working over VNC.

#### Scenario: Low-delay picture
- **WHEN** a browser on the same host opens the web client of a `labwc` container, or a `gnome` container on `ubuntu:26.04`, started with `-p 6080:80 -p 8443:8443/udp`
- **THEN** the page shows the desktop through WebRTC, and a window moved through VNC appears in its new place in the video within 300 ms

#### Scenario: Sound
- **WHEN** the user turns sound on in the web client and a desktop application plays a sound
- **THEN** the browser plays it

#### Scenario: Encoder cleanup
- **WHEN** the last browser tab with a WebRTC view is closed
- **THEN** no ffmpeg process remains 15 seconds later

#### Scenario: Port in use
- **WHEN** `WEBRTC_PORT` is already bound inside the container
- **THEN** the log says so, `/api/state` reports `webrtcAvailable: false` and VNC works

### Requirement: WebRTC signaling
`GET /api/webrtc` SHALL upgrade to a WebSocket on which the browser sends an SDP offer for receive-only video and audio and `vncd` answers with an SDP answer. The path SHALL follow the web password and `RELATIVE_URL_ROOT` like the other API paths, SHALL answer 403 when `Sec-Fetch-Site` is `cross-site`, and SHALL answer 404 in the X11 flavors. The UDP socket SHALL drop datagrams that do not belong to a peer created through signaling.

#### Scenario: Cross-site page
- **WHEN** a page on another site opens a WebSocket to `/api/webrtc`
- **THEN** the upgrade is refused with 403

#### Scenario: Password
- **WHEN** the container runs with `WEB_PASSWORD` and a client opens `/api/webrtc` without credentials
- **THEN** the response is 401

### Requirement: Web client WebRTC view
When `api/state` reports `webrtcAvailable`, the web client SHALL show the WebRTC video over the noVNC canvas, scaled the same way, while keyboard and mouse still go through VNC. Sound SHALL start muted and a control SHALL turn it on. When no WebRTC connection is up after 5 seconds, or it drops, the client SHALL remove the video so the VNC picture shows, and SHALL try WebRTC again on the next VNC reconnect. `?webrtc=0` in the URL query or fragment SHALL keep the client on the VNC picture.

#### Scenario: UDP blocked
- **WHEN** the container runs without publishing the UDP port and a browser opens the web client
- **THEN** the desktop shows through VNC within 6 seconds and can be used

#### Scenario: Opt out
- **WHEN** a browser opens `/?webrtc=0` on a `labwc` container
- **THEN** no peer connection is created and the desktop shows through VNC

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

### Requirement: Web password
`WEB_PASSWORD` SHALL be the password of the web side. An empty value SHALL count as unset. `HTTP_PASSWORD`, its former name, SHALL NOT be read as a password: when `HTTP_PASSWORD` is set to a non-empty value and `WEB_PASSWORD` is not, `vncd` SHALL exit at start with an error that names `WEB_PASSWORD`, before starting any program, so a container that relied on the old name does not come up without a password. When both are set, `WEB_PASSWORD` SHALL be used and `HTTP_PASSWORD` SHALL be ignored without a warning. When a web password is set, every request on the public HTTP ports SHALL be served only with a valid session or valid password credentials, except `POST /api/login` and the login page; this covers the web client and its static files, the VNC WebSocket, and every `/api/` path including the agent endpoints and `/api/mcp`. The password SHALL be compared over its full length in constant time. A request without access SHALL get the login page with status 401 when it is a `GET` for a page path outside `/api/` and other than the WebSocket endpoints, and status 401 with no body otherwise. No response SHALL carry `WWW-Authenticate: Basic`.

#### Scenario: Login page instead of the browser popup
- **WHEN** the container runs with `WEB_PASSWORD=secret` and a browser opens `/`
- **THEN** the DeskDuet login page is shown and the browser shows no credentials popup

#### Scenario: Paths without a session
- **WHEN** the container runs with `WEB_PASSWORD=secret` and a client without a session or credentials opens `/websockify`, `/api/state`, `/api/upload` or `/api/mcp`
- **THEN** each request gets status 401

#### Scenario: Alias
- **WHEN** the container starts with only `HTTP_PASSWORD=secret`
- **THEN** `vncd` exits with an error that names `WEB_PASSWORD`, and nothing listens on the web port

#### Scenario: Both set
- **WHEN** the container runs with `WEB_PASSWORD=a` and `HTTP_PASSWORD=b`
- **THEN** the password `a` logs in and `b` is refused

#### Scenario: No web password
- **WHEN** neither `WEB_PASSWORD` nor `HTTP_PASSWORD` is set
- **THEN** the page and the API are served without a login, as before

### Requirement: Login page and sessions
With a web password set, the login page SHALL have one password field and a log-in button, in the visual style of the dock, and SHALL work without loading other files from the gateway. It SHALL send the password to `POST /api/login` with a JSON body `{"password": P}`. A correct password SHALL answer 204 and set a cookie `deskduet_session` holding a new random session token of at least 128 bits, with `HttpOnly`, `SameSite=Strict`, `Path` set to the page's root path (including `RELATIVE_URL_ROOT`), `Max-Age` of 7 days, and `Secure` when the request arrived with `X-Forwarded-Proto: https`. The page SHALL then load the desktop with no further password prompt. A wrong password SHALL answer 401 and the page SHALL say the password is wrong. `POST /api/login` SHALL refuse a body that is not `application/json` with 415, SHALL refuse with 403 a request whose `Sec-Fetch-Site` is present and is neither `same-origin` nor `none`, and SHALL answer 404 when no web password is set.

Sessions SHALL be kept only in `vncd`'s memory. A session SHALL end when it has not been used for 7 days, when it is logged out, and when `vncd` restarts. Each request made with a session SHALL renew its 7 days.

#### Scenario: Log in
- **WHEN** the user types the correct password on the login page
- **THEN** the desktop opens with no further prompt, also when `VNC_PASSWORD` is set

#### Scenario: Wrong password
- **WHEN** the user types a wrong password
- **THEN** the login page stays and says the password is wrong

#### Scenario: Container restart
- **WHEN** a logged-in browser reloads the page after the container restarted
- **THEN** the login page is shown

#### Scenario: Idle expiry
- **WHEN** a session has not been used for 7 days
- **THEN** requests with its cookie get 401 and the page shows the login page

### Requirement: Password credentials for scripts
With a web password set, a request carrying `Authorization: Bearer <password>` SHALL be served like a request with a session. A request carrying HTTP basic credentials with any user name and the web password SHALL also be served. Neither SHALL create a session or set a cookie.

#### Scenario: MCP client with bearer
- **WHEN** `AGENT_API=true` and `WEB_PASSWORD=secret` are set and an MCP client sends `Authorization: Bearer secret` to `/api/mcp`
- **THEN** the MCP calls work, and the same calls without the header get 401

#### Scenario: Existing basic-auth script
- **WHEN** a script calls `/api/state` with basic credentials `anyname:secret`
- **THEN** the response is 200

### Requirement: Login throttling
Each wrong password, whether sent to `/api/login` or in an `Authorization` header, SHALL be answered no sooner than 1 second after it arrived. After 10 wrong passwords from one client address within 15 minutes, `vncd` SHALL answer every further password attempt from that address with 429 and without checking the password, until 15 minutes have passed since the first of those 10. The client address SHALL be the TCP peer address.

#### Scenario: Repeated wrong passwords
- **WHEN** one client sends 10 wrong passwords within a minute and then the correct one
- **THEN** each wrong attempt takes at least 1 second to answer and the 11th attempt gets 429

### Requirement: Log out
`POST /api/logout` SHALL end the session named by the request's cookie, close every WebSocket opened with that session, answer 204, and clear the cookie. It SHALL refuse with 403 a request whose `Sec-Fetch-Site` is present and is neither `same-origin` nor `none`.

#### Scenario: Log out from the dock
- **WHEN** the user chooses "Log out" in the dock settings
- **THEN** the page shows the login page, the desktop connection closes, and a request with the old cookie gets 401

### Requirement: Warning when the web side is open
When no web password is set, `vncd` SHALL log a warning at start that the web page and API need no password. When the agent API is also on, the warning SHALL say that anyone who reaches the port can control the desktop through the agent API, and SHALL name `WEB_PASSWORD`.

#### Scenario: Agent API without a password
- **WHEN** the container starts with no `AGENT_API` setting and no web password
- **THEN** the log has a warning that names `WEB_PASSWORD` and says agents can control the desktop without a password

#### Scenario: Agent API off without a password
- **WHEN** the container starts with `AGENT_API=false` and no web password
- **THEN** the log has a warning that the web page and API need no password

### Requirement: Browser API
`vncd` SHALL serve every path under `/api/browser/` as a proxy to Chromium's DevTools endpoint on 127.0.0.1:9222, with the `/api/browser` prefix removed: plain HTTP requests (such as `GET /api/browser/json/version` and `PUT /api/browser/json/new`) and WebSocket upgrades (such as `/api/browser/devtools/browser/<id>`). The proxy SHALL send Chromium `Host: 127.0.0.1:9222`, no `Origin` header and none of the client's `Authorization` or `Cookie` headers. In JSON answers it SHALL rewrite every `ws://127.0.0.1:9222/` URL to the same path under `/api/browser/` on the host, scheme and `RELATIVE_URL_ROOT` the client used, with `wss` when the request carries `X-Forwarded-Proto: https`.

When nothing accepts connections on 127.0.0.1:9222, `vncd` SHALL start Chromium as the desktop user on the desktop, wait until the port accepts connections, and then answer the request. Only one start SHALL run at a time. If the port does not open within 15 seconds, the answer SHALL be 503 with a message saying that Chromium did not open its DevTools port.

`/api/browser` SHALL be served only when the agent API is on and SHALL answer 404 otherwise. It SHALL require the web password like the other API paths and refuse requests whose `Origin` names another host with 403. A WebSocket opened with a web session SHALL be closed when that session ends.

#### Scenario: Discovery through the web port
- **WHEN** `WEB_PASSWORD=secret`, Chromium runs with CDP, and a client requests `http://localhost:6080/api/browser/json/version` with `Authorization: Bearer secret`
- **THEN** the answer is Chromium's version JSON, and its `webSocketDebuggerUrl` starts with `ws://localhost:6080/api/browser/devtools/browser/`

#### Scenario: Playwright MCP drives the desktop browser
- **WHEN** Playwright MCP runs with `--cdp-endpoint http://localhost:6080/api/browser` and `--cdp-header "Authorization: Bearer secret"` and is asked to open `https://example.com`
- **THEN** the page opens in the Chromium window on the desktop, visible over VNC, and the tool returns an accessibility snapshot of it

#### Scenario: Chromium not running
- **WHEN** the agent API is on, no Chromium runs, and a client requests `/api/browser/json/version`
- **THEN** a Chromium window appears on the desktop and the answer is the version JSON

#### Scenario: Without the agent API
- **WHEN** the container runs with `AGENT_API=false` and a client requests `/api/browser/json/version`
- **THEN** the answer is 404 and no Chromium is started

#### Scenario: Without the password
- **WHEN** `WEB_PASSWORD` is set and a client requests `/api/browser/json/version` with no credentials
- **THEN** the answer is 401 and nothing reaches Chromium

#### Scenario: Behind a reverse proxy with a URL root
- **WHEN** `RELATIVE_URL_ROOT=desk` and a TLS proxy forwards `https://example.com/desk/api/browser/json/list` with `X-Forwarded-Proto: https`
- **THEN** every `webSocketDebuggerUrl` in the answer starts with `wss://example.com/desk/api/browser/devtools/page/`

### Requirement: Agent API on by default
The agent endpoints `/api/screenshot`, `/api/input`, `/api/windows` and `/api/mcp` SHALL be served unless `AGENT_API` is `false` (also `0` or `no`); when it is, they SHALL answer 404. They SHALL be subject to the web password and `RELATIVE_URL_ROOT` like the other API paths. A request whose `Origin` header names a host other than the `Host` header SHALL be refused with 403, and a `POST` whose `Content-Type` is not `application/json` SHALL be refused with 415.

#### Scenario: Enabled by default
- **WHEN** the container runs without `AGENT_API` and a client requests `/api/screenshot`
- **THEN** the response is a PNG of the screen

#### Scenario: Turned off
- **WHEN** the container runs with `AGENT_API=false` and a client requests `/api/screenshot`
- **THEN** the response is 404

#### Scenario: Cross-site request
- **WHEN** the agent API is on and a request to `/api/input` from `http://localhost:6080` carries `Origin: https://evil.example`
- **THEN** the response is 403 and no input is sent to the desktop

#### Scenario: Authentication
- **WHEN** the agent API is on, `WEB_PASSWORD` is set and a client posts to `/api/mcp` without credentials
- **THEN** the response is 401

### Requirement: Browser API at the root
When the agent API is on, `vncd` SHALL also serve `/json`, every path under `/json/` and every path under `/devtools/` as the Browser API serves the same path under `/api/browser/`, under `RELATIVE_URL_ROOT` like the other paths, with the same password, cross-site refusal and end of WebSocket with the session. JSON answers SHALL carry WebSocket URLs under `/api/browser/`. When the agent API is off these paths SHALL answer 404.

#### Scenario: Client that drops the path
- **WHEN** the container runs with no `WEB_PASSWORD` and `agent-browser --cdp http://localhost:6080 open https://example.com` runs
- **THEN** the page opens in the Chromium window on the desktop

#### Scenario: Password still required
- **WHEN** `WEB_PASSWORD` is set and a client requests `/json/version` with no credentials
- **THEN** the answer is 401 and nothing reaches Chromium

#### Scenario: Agent API off
- **WHEN** `AGENT_API=false` and a client requests `/json/version`
- **THEN** the answer is 404

### Requirement: Browser API password in the URL
The Browser API paths, under `/api/browser` and at the root, SHALL also accept the web password as the query parameter `token`, with the same rate limit as a password in a header. `vncd` SHALL remove `token` from the query before forwarding the request to Chromium. No other path SHALL accept `token`.

#### Scenario: agent-browser with a password
- **WHEN** `WEB_PASSWORD=secret` is set and `agent-browser --cdp "ws://localhost:6080/api/browser/devtools/browser/<id>?token=secret" open https://example.com` runs
- **THEN** the page opens in the Chromium window on the desktop

#### Scenario: Token kept from Chromium
- **WHEN** a client sends `PUT /api/browser/json/new?about:blank&token=secret`
- **THEN** Chromium gets `/json/new?about:blank`

#### Scenario: Other paths
- **WHEN** a client requests `/api/state?token=secret` with no other credentials
- **THEN** the answer is 401
