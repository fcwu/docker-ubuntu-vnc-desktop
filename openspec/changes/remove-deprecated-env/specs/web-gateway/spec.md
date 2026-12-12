## MODIFIED Requirements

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

### Requirement: WebRTC signaling
`GET /api/webrtc` SHALL upgrade to a WebSocket on which the browser sends an SDP offer for receive-only video and audio and `vncd` answers with an SDP answer. The path SHALL follow the web password and `RELATIVE_URL_ROOT` like the other API paths, SHALL answer 403 when `Sec-Fetch-Site` is `cross-site`, and SHALL answer 404 in the X11 flavors. The UDP socket SHALL drop datagrams that do not belong to a peer created through signaling.

#### Scenario: Cross-site page
- **WHEN** a page on another site opens a WebSocket to `/api/webrtc`
- **THEN** the upgrade is refused with 403

#### Scenario: Password
- **WHEN** the container runs with `WEB_PASSWORD` and a client opens `/api/webrtc` without credentials
- **THEN** the response is 401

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

## REMOVED Requirements

### Requirement: Removed HTTPS settings
**Reason**: Built-in HTTPS was removed in v3; the warning for a leftover `SSL_PORT` has served its purpose. `vncd` reads no `SSL_*` variable and still serves plain HTTP only.
**Migration**: Remove `SSL_PORT`, `SSL_CERT` and `SSL_KEY` and terminate TLS in a reverse proxy, as the README describes.
