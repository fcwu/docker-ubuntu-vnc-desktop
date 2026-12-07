## ADDED Requirements

### Requirement: Clipboard bridge
`vncd` SHALL connect to the X display `:1` and keep the gateway's clipboard text in sync with the X `CLIPBOARD` selection. When another X client takes `CLIPBOARD`, `vncd` SHALL read it as `UTF8_STRING`, or as `STRING` decoded as Latin-1 when the owner does not offer `UTF8_STRING`, including `INCR` transfers, and publish it to the gateway. When the gateway receives text from a browser, `vncd` SHALL take ownership of `CLIPBOARD` and `PRIMARY` and serve the text for the targets `TARGETS`, `UTF8_STRING`, `STRING`, `TEXT` and `text/plain;charset=utf-8`. When the X server restarts (for example after `/api/reset`), `vncd` SHALL reconnect within a few seconds. x11vnc keeps its own clipboard handling for VNC viewers on port 5900, which RFB limits to Latin-1.

#### Scenario: Desktop copy reaches the gateway
- **WHEN** a desktop application copies `複製 copy` to `CLIPBOARD`
- **THEN** clients of `/api/clipboard` receive `{"text":"複製 copy","initial":false}`

#### Scenario: Browser text is pasteable in the desktop
- **WHEN** the gateway receives `{"text":"貼上 paste"}`
- **THEN** `xclip -o -selection clipboard -t UTF8_STRING` and `xclip -o -selection primary` on `:1` both print `貼上 paste`

#### Scenario: Desktop restart
- **WHEN** `/api/reset` restarts Xvfb and a desktop application then copies `重啟` to `CLIPBOARD`
- **THEN** clients of `/api/clipboard` receive `重啟`
