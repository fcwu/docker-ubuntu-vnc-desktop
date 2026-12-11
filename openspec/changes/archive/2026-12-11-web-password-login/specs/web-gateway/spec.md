## ADDED Requirements

### Requirement: Web password
`WEB_PASSWORD` SHALL be the password of the web side. `HTTP_PASSWORD` SHALL be accepted as an alias: when only `HTTP_PASSWORD` is set, it SHALL act as `WEB_PASSWORD`; when both are set, `WEB_PASSWORD` SHALL be used and `vncd` SHALL log at start that `HTTP_PASSWORD` is ignored. An empty value SHALL count as unset. When a web password is set, every request on the public HTTP ports SHALL be served only with a valid session or valid password credentials, except `POST /api/login` and the login page; this covers the web client and its static files, the VNC WebSocket, and every `/api/` path including the agent endpoints and `/api/mcp`. The password SHALL be compared over its full length in constant time. A request without access SHALL get the login page with status 401 when it is a `GET` for a page path outside `/api/` and other than the WebSocket endpoints, and status 401 with no body otherwise. No response SHALL carry `WWW-Authenticate: Basic`.

#### Scenario: Login page instead of the browser popup
- **WHEN** the container runs with `WEB_PASSWORD=secret` and a browser opens `/`
- **THEN** the DeskDuet login page is shown and the browser shows no credentials popup

#### Scenario: Paths without a session
- **WHEN** the container runs with `WEB_PASSWORD=secret` and a client without a session or credentials opens `/websockify`, `/api/state`, `/api/upload` or `/api/mcp`
- **THEN** each request gets status 401

#### Scenario: Alias
- **WHEN** the container runs with only `HTTP_PASSWORD=secret`
- **THEN** it behaves the same as with `WEB_PASSWORD=secret`

#### Scenario: Both set
- **WHEN** the container runs with `WEB_PASSWORD=a` and `HTTP_PASSWORD=b`
- **THEN** the password `a` logs in, `b` is refused, and the log says `HTTP_PASSWORD` is ignored

#### Scenario: No web password
- **WHEN** neither variable is set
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
When no web password is set, `vncd` SHALL log a warning at start that the web page and API need no password. When `AGENT_API` is also enabled, the warning SHALL say that anyone who reaches the port can control the desktop through the agent API, and SHALL name `WEB_PASSWORD`.

#### Scenario: Agent API without a password
- **WHEN** the container starts with `AGENT_API=true` and no web password
- **THEN** the log has a warning that names `WEB_PASSWORD` and says agents can control the desktop without a password

## MODIFIED Requirements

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

### Requirement: Floating dock
The web client SHALL replace noVNC's side control bar with a dock at the top center of the page. The dock SHALL show the connection state and screen size, and SHALL have controls for: sound (only while the WebRTC picture is shown), the on-screen keyboard (touch devices only), extra keys (Ctrl, Alt, Windows, Tab, Esc, Ctrl+Alt+Del), clipboard, fit desktop to window, full screen, settings, and pin. The settings popover SHALL have "Resize desktop with window", local scaling, quality, view only and disconnect, and "Log out" when a web password is set. Each noVNC control SHALL act through noVNC's own button or setting, so its effect and stored value are the same as in noVNC. "Log out" SHALL end the session through `/api/logout` and show the login page.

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

## REMOVED Requirements

### Requirement: HTTP basic authentication
**Reason**: Replaced by the web password with a login page, sessions and bearer credentials (see "Web password").
**Migration**: `HTTP_PASSWORD` keeps working as an alias of `WEB_PASSWORD`. Browsers get the login page instead of the basic-auth popup. Scripts that send basic credentials keep working with any user name; new scripts should send `Authorization: Bearer <password>`.
