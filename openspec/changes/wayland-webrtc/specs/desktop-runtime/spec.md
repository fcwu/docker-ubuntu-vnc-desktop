## MODIFIED Requirements

### Requirement: Supervised desktop process set
The runtime SHALL start the VNC server on port 5900 and the desktop session for the image flavor, and SHALL restart any of them that exits while the container is running. The flavor process sets are:
- `xfce4`: TigerVNC `Xvnc` as the X server on display `:1` and the VNC server, then the Xfce session
- `gnome`: `Xvnc` as above, a system D-Bus daemon, then the GNOME session
- `labwc`: a session D-Bus daemon, PipeWire, WirePlumber, pipewire-pulse, labwc on the headless backend, then wayvnc attached to labwc once its Wayland socket exists

#### Scenario: Desktop comes up
- **WHEN** the container starts with no environment variables
- **THEN** within 30 seconds a VNC client connected to port 5900 sees a 1024x768 desktop of the image flavor

#### Scenario: Crashed process restarts
- **WHEN** the desktop session process is killed
- **THEN** the session runs again within 15 seconds and a VNC client on port 5900 sees it

#### Scenario: Compositor restart
- **WHEN** labwc is killed in a `labwc` container
- **THEN** labwc and wayvnc run again within 15 seconds and a VNC client on port 5900 sees the desktop

### Requirement: VNC options
In the `xfce4` and `gnome` flavors, `VNC_PASSWORD` SHALL make Xvnc require that password (VNC authentication, only its first 8 characters count), and `XVNC_ARGS` SHALL be appended to the Xvnc command line, split with shell quoting rules. In the `labwc` flavor, `VNC_PASSWORD` SHALL make wayvnc require the desktop user's name and that password, offering security types that noVNC supports, and `XVNC_ARGS` SHALL be ignored with a warning in the log. Without `VNC_PASSWORD` the VNC server SHALL accept connections without a password. When `X11VNC_ARGS` is set, the runtime SHALL log a warning that names `XVNC_ARGS` and SHALL NOT pass its value to any program.

#### Scenario: VNC password
- **WHEN** an `xfce4` container starts with `VNC_PASSWORD=secret`
- **THEN** a VNC client on port 5900 must supply `secret` to connect, and the web client prompts for it

#### Scenario: VNC password on Wayland
- **WHEN** a `labwc` container starts with `USER=doro` and `VNC_PASSWORD=secret`
- **THEN** noVNC asks for a user name and password, and connects with `doro` and `secret`

#### Scenario: Extra Xvnc arguments
- **WHEN** `XVNC_ARGS="-ZlibLevel 1 -CompareFB 0"` is set
- **THEN** the running Xvnc command line ends with `-ZlibLevel 1 -CompareFB 0`

#### Scenario: Extra x11vnc arguments
- **WHEN** `X11VNC_ARGS="-multiptr"` is set
- **THEN** the desktop starts, the log warns that `X11VNC_ARGS` is ignored and names `XVNC_ARGS`, and no process gets `-multiptr`

### Requirement: Screen resolution
`RESOLUTION=WxH` SHALL set a fixed screen size and disable automatic resizing by the web client. Without it the initial size SHALL be 1024x768 and the web client MAY resize it. Widths and heights outside 1..8192 SHALL be rejected at startup. A resize SHALL change the size of the running screen, keeping the desktop session, its windows and VNC connections: through RANDR in the X11 flavors, through the output mode of the headless output in the `labwc` flavor. Only when that fails SHALL the runtime restart the display group at the new size. VNC clients SHALL NOT be able to change the screen size themselves.

#### Scenario: Fixed resolution
- **WHEN** the container starts with `RESOLUTION=1920x1080`
- **THEN** the screen is 1920x1080 and `/api/state` reports `fixedResolution: true`

#### Scenario: Windows stay open
- **WHEN** a terminal window is open and the screen is resized from 1024x768 to 1600x900 and then to 900x600
- **THEN** the same terminal window exists after each resize and the panel spans the new width

### Requirement: Clipboard bridge
`vncd` SHALL keep the gateway's clipboard text in sync with the desktop clipboard.

In the X11 flavors `vncd` SHALL connect to the X display `:1` and follow the X `CLIPBOARD` selection. When another X client takes `CLIPBOARD`, `vncd` SHALL read it as `UTF8_STRING`, or as `STRING` decoded as Latin-1 when the owner does not offer `UTF8_STRING`, including `INCR` transfers, and publish it to the gateway. When the gateway receives text from a browser, `vncd` SHALL take ownership of `CLIPBOARD` and `PRIMARY` and serve the text for the targets `TARGETS`, `UTF8_STRING`, `STRING`, `TEXT` and `text/plain;charset=utf-8`. Xvnc handles the clipboard for VNC viewers on port 5900 itself.

In the `labwc` flavor `vncd` SHALL follow the Wayland clipboard through the data-control protocol, read new selections as `text/plain;charset=utf-8` and publish them, and SHALL set both the clipboard and the primary selection to text from the browser.

When the display server restarts, `vncd` SHALL reconnect within a few seconds.

#### Scenario: Desktop copy reaches the gateway
- **WHEN** a desktop application copies `複製 copy` to the clipboard
- **THEN** clients of `/api/clipboard` receive `{"text":"複製 copy","initial":false}`

#### Scenario: Browser text is pasteable in the desktop
- **WHEN** the gateway receives `{"text":"貼上 paste"}` in an X11 flavor
- **THEN** `xclip -o -selection clipboard -t UTF8_STRING` and `xclip -o -selection primary` on `:1` both print `貼上 paste`

#### Scenario: Browser text on Wayland
- **WHEN** the gateway receives `{"text":"貼上 paste"}` in the `labwc` flavor
- **THEN** `wl-paste` and `wl-paste --primary` as the desktop user both print `貼上 paste`

#### Scenario: Desktop restart
- **WHEN** the display server restarts and a desktop application then copies `重啟` to the clipboard
- **THEN** clients of `/api/clipboard` receive `重啟`

### Requirement: Extra supervised programs
The runtime SHALL read `[program:<name>]` sections from `/etc/supervisor/conf.d/*.conf` and supervise each program with the keys `command`, `user`, `directory`, `environment`, `priority` and `autostart`. These programs SHALL get `DISPLAY=:1` in the X11 flavors, and `WAYLAND_DISPLAY`, `XDG_RUNTIME_DIR` of the desktop user and Xwayland's `DISPLAY=:0` in the `labwc` flavor. Unknown keys SHALL be ignored with a warning.

#### Scenario: Mounted program definition
- **WHEN** a file `/etc/supervisor/conf.d/clock.conf` contains `[program:clock]` with `command=/usr/bin/xclock`
- **THEN** an xclock window appears on the desktop and is restarted if it is closed

#### Scenario: Extra program on labwc
- **WHEN** the `labwc` image runs with a mounted `[program:term]` whose command is `foot`
- **THEN** a foot window appears on the labwc desktop

## ADDED Requirements

### Requirement: Sound server
In the `labwc` flavor the runtime SHALL run PipeWire, WirePlumber and pipewire-pulse as the desktop user, so programs that use PulseAudio, PipeWire or ALSA through the PulseAudio plugin play to the `vncd` sink. The sound server SHALL NOT need `/dev/snd`.

#### Scenario: Sound without a device
- **WHEN** a `labwc` container without `/dev/snd` plays a sound with `paplay`
- **THEN** the command succeeds and the monitor of the `vncd` sink carries the sound

### Requirement: Wayland agent
In the `labwc` flavor `vncd` SHALL implement the agent operations through Wayland protocols with the same HTTP and MCP interface as the X11 flavors. Screenshots SHALL come from wlr-screencopy of the output. Pointer input SHALL use the virtual pointer protocol in screen pixels. Keys and text SHALL use a virtual keyboard whose keymap contains every keysym the request needs, so text outside the user's keyboard layout, Chinese included, is typed without changing the layout of other input devices. The window list SHALL report title, app ID as `class`, and the active window from the foreign-toplevel protocol, with `x`, `y`, `width` and `height` set to `null`. After labwc restarts, the next request SHALL work without restarting `vncd`.

#### Scenario: Typing Chinese on Wayland
- **WHEN** a terminal has focus and a client sends `{"actions":[{"type":"type","text":"aA中文 hi!測"}]}` to `/api/input`, then presses `Return`
- **THEN** the terminal shows `aA中文 hi!測` on the command line

#### Scenario: Window list on Wayland
- **WHEN** a foot terminal and Chromium are open and a client requests `/api/windows`
- **THEN** both windows are listed with their titles and app IDs, one of them as `active`, and geometry fields are `null`

### Requirement: Text input on Wayland
In the `labwc` flavor `/api/type` SHALL type its text into the focused window, including characters outside the user's keyboard layout, through a virtual keyboard, or through the input method protocol when the focused program has text input enabled and labwc offers that protocol. Keys typed through VNC more than 50 ms before a request, and keys typed after it returns, SHALL arrive in order and with the user's layout. No character of the text SHALL be lost, whichever character comes first.

#### Scenario: Composed Chinese in Chromium
- **WHEN** Chromium on Wayland has a text field focused and a client posts `{"text":"中文輸入"}` to `/api/type`
- **THEN** the response is 200 and the field shows `中文輸入`

#### Scenario: Mixed with VNC keys
- **WHEN** the user types `ab` through VNC, the bridge posts `中文`, and the user types `cd` through VNC, in foot and in Chromium
- **THEN** each program shows `ab中文cd`
