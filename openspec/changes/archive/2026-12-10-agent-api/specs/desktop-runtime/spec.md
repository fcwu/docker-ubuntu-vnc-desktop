## ADDED Requirements

### Requirement: X agent
`vncd` SHALL read the screen and inject input on the X display `:1` without external tools. Screenshots SHALL come from the root window. Pointer and keyboard input SHALL use the XTEST extension. Text SHALL be typed with the keycodes of the current keyboard map where they exist; characters without a keycode SHALL be typed through a spare keycode bound temporarily to their keysym, which SHALL be cleared again after the text is typed. Concurrent requests SHALL be performed one after another, never interleaved. After `/api/reset` restarts the X server, the next request SHALL work without restarting `vncd`.

#### Scenario: Keyboard map restored
- **WHEN** a client types `測試` and the request completes
- **THEN** `xmodmap -pke` on `:1` prints the same map as before the request

#### Scenario: After reset
- **WHEN** `/api/reset` restarts the desktop and a client then requests `/api/screenshot`
- **THEN** the response is a PNG of the new screen size
