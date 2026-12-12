## ADDED Requirements

### Requirement: Dock in an embedded page
When the client page runs inside an `<iframe>` of another page, it SHALL NOT show the dock, the dock's handle, the "Sound is off" notice, or its own progress messages, so that only the desktop shows; failure messages SHALL still show. The query parameter `dock=1` on the page URL SHALL show the dock inside an iframe as in a top-level page, and `dock=0` SHALL hide it in a top-level page too. noVNC's own control bar SHALL stay hidden whether the dock shows or not. With the dock hidden, a click on the desktop SHALL give it keyboard focus as with the dock shown, and the clipboard SHALL still follow the desktop through the browser's clipboard while the page has focus, where the browser allows the page to use it.

The page SHALL end the session through `/api/logout` and show the login page when its parent window posts the message `{"deskduet": "logout"}`, as a JSON string or an object, from any origin. It SHALL ignore that message from any other window.

#### Scenario: Embedded page
- **WHEN** a page on another origin embeds the client page with `<iframe src="http://host:6080/">`
- **THEN** the iframe shows the desktop with no dock, no handle and no noVNC control bar, and keys typed after a click on the desktop reach the desktop

#### Scenario: Dock asked for in an iframe
- **WHEN** a page embeds the client page with `<iframe src="http://host:6080/?dock=1">`
- **THEN** the dock shows and behaves as in a top-level page

#### Scenario: Dock hidden in a top-level page
- **WHEN** the user opens `http://host:6080/?dock=0` in a browser tab
- **THEN** the page shows the desktop with no dock and no noVNC control bar

#### Scenario: Host page logs out
- **WHEN** `WEB_PASSWORD` is set, the client page is embedded by a page on the same site, and that page posts `{"deskduet": "logout"}` to the iframe's window
- **THEN** the iframe shows the login page and a request with the old cookie gets 401
