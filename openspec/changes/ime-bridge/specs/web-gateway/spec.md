## ADDED Requirements

### Requirement: Text input API
`POST /api/type` with a JSON body `{"text": T}` SHALL type `T` into the desktop's focused window as key presses, including characters that are not on the desktop keyboard map such as Chinese. It SHALL respond 200 once every character has been typed. The endpoint SHALL be served whether or not `AGENT_API` is enabled. It SHALL be subject to `HTTP_PASSWORD` and `RELATIVE_URL_ROOT` like the other API paths, SHALL refuse with 403 a request whose `Sec-Fetch-Site` is neither `same-origin` nor `none`, without comparing `Origin` with `Host`, and SHALL refuse a body that is not `application/json` with 415. A body that is not valid JSON, has no string `text`, or holds more than 4096 characters SHALL be refused with 400 without typing anything. Typing any number of distinct characters SHALL NOT exhaust the desktop keyboard map.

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
