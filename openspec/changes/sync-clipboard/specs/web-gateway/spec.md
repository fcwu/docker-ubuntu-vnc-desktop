## ADDED Requirements

### Requirement: Clipboard channel
A WebSocket upgrade on `/api/clipboard` SHALL carry the desktop clipboard as UTF-8 text in JSON text frames. On connect the gateway SHALL send `{"text": T, "initial": true}` with the current desktop clipboard text (empty when there is none). When the desktop clipboard changes, it SHALL send `{"text": T, "initial": false}` to every connected client except the one the change came from. A client message `{"text": T}` SHALL set the desktop clipboard to `T`. Text larger than 1 MiB of UTF-8 and malformed messages SHALL be ignored without closing the connection. The endpoint SHALL be subject to `HTTP_PASSWORD` and `RELATIVE_URL_ROOT` like the other API paths.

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
- **WHEN** `HTTP_PASSWORD` is set and a client opens `/api/clipboard` without credentials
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
