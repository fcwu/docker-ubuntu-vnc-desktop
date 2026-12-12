# desktop-runtime Specification

## Purpose
Defines how the container starts, prepares the desktop user, keeps the X server, desktop session and VNC server running, and shuts them down, all configured through environment variables.

## Requirements

### Requirement: Single entrypoint process
The container entrypoint SHALL be one process that runs as PID 1, reaps every exited child including orphaned descendants, and stays in the foreground until the container is stopped. `/startup.sh` SHALL exec the same entrypoint so images that override the entrypoint with `/startup.sh` keep working.

#### Scenario: Orphaned processes are reaped
- **WHEN** a desktop application double-forks and its intermediate parent exits
- **THEN** no `<defunct>` process remains in `ps` output after the grandchild exits

#### Scenario: Legacy entrypoint path
- **WHEN** the container is started with `--entrypoint /startup.sh`
- **THEN** the desktop starts the same way as with the default entrypoint

### Requirement: Supervised desktop process set
The runtime SHALL start the VNC server on port 5900 and the desktop session for the image flavor, and SHALL restart any of them that exits while the container is running. The flavor process sets are:
- `xfce4`: TigerVNC `Xvnc` as the X server on display `:1` and the VNC server, then the Xfce session
- `gnome` on `ubuntu:24.04` and `debian:13`: `Xvnc` as above, a system D-Bus daemon, then the GNOME session
- `gnome` on `ubuntu:26.04`: a system D-Bus daemon, a session D-Bus daemon, PipeWire, WirePlumber, pipewire-pulse, GNOME Shell as a headless Wayland compositor, then the VNC server inside `vncd` attached to GNOME Shell once it is up
- `labwc`: a session D-Bus daemon, PipeWire, WirePlumber, pipewire-pulse, labwc on the headless backend, then wayvnc attached to labwc once its Wayland socket exists

#### Scenario: Desktop comes up
- **WHEN** the container starts with no environment variables
- **THEN** within 30 seconds, or 60 seconds for `gnome`, a VNC client connected to port 5900 sees a 1024x768 desktop of the image flavor

#### Scenario: Crashed process restarts
- **WHEN** the desktop session process is killed
- **THEN** the session runs again within 15 seconds and a VNC client on port 5900 sees it

#### Scenario: Compositor restart
- **WHEN** labwc is killed in a `labwc` container
- **THEN** labwc and wayvnc run again within 15 seconds and a VNC client on port 5900 sees the desktop

#### Scenario: GNOME Shell restart on Wayland
- **WHEN** `gnome-shell` is killed in a `gnome` container on `ubuntu:26.04`
- **THEN** GNOME Shell runs again within 30 seconds, and VNC clients that reconnect, and the WebRTC view after its next reconnect, show the desktop

### Requirement: Desktop user
When `USER` is set to a name other than `root`, the runtime SHALL create that account if missing (home `/home/$USER`, shell `/bin/bash`, groups `adm` and `sudo`), set its password to `PASSWORD` (default `ubuntu`), copy the default desktop settings from `/root` without overwriting existing files, and run the window manager and desktop session as that user. When `USER` is unset or `root`, the desktop runs as root with home `/root`. Restarting the container SHALL NOT fail because the account already exists.

#### Scenario: Custom user
- **WHEN** the container starts with `USER=doro PASSWORD=pw`
- **THEN** the desktop processes run as `doro`, `HOME` is `/home/doro`, and `su doro` accepts `pw`

#### Scenario: Container restart with existing user
- **WHEN** a container created with `USER=doro` is stopped and started again
- **THEN** the desktop starts and the home directory content is preserved

#### Scenario: Invalid user name
- **WHEN** `USER` contains characters outside `[a-z0-9_-]` or starts with a digit or dash
- **THEN** the container exits with a non-zero status and an error message naming `USER`

### Requirement: VNC options
`VNC_PASSWORD` SHALL protect only the VNC server on port 5900, for VNC viewers that connect there directly; the web client SHALL never ask for it. In the X11 flavors, `VNC_PASSWORD` SHALL make Xvnc require that password (VNC authentication, only its first 8 characters count), and `XVNC_ARGS` SHALL be appended to the Xvnc command line, split with shell quoting rules. In `gnome` on `ubuntu:26.04`, `VNC_PASSWORD` SHALL make the VNC server in `vncd` require that password with VNC authentication, only its first 8 characters counting, and `XVNC_ARGS` SHALL be ignored with a warning in the log. In the `labwc` flavor, `VNC_PASSWORD` SHALL make wayvnc require the desktop user's name and that password, and `XVNC_ARGS` SHALL be ignored with a warning in the log. Without `VNC_PASSWORD` the VNC server SHALL accept connections without a password. `X11VNC_ARGS` SHALL be ignored without a warning and SHALL NOT be passed to any program.

#### Scenario: VNC password
- **WHEN** an `xfce4` container starts with `VNC_PASSWORD=secret`
- **THEN** a VNC client on port 5900 must supply `secret` to connect, and the web client connects without asking for it

#### Scenario: VNC password on GNOME on Wayland
- **WHEN** a `gnome` container on `ubuntu:26.04` starts with `VNC_PASSWORD=secret`
- **THEN** TigerVNC's `vncviewer` on port 5900 asks only for a password and connects with `secret`, and a wrong password is refused

#### Scenario: VNC password on Wayland
- **WHEN** a `labwc` container starts with `USER=doro` and `VNC_PASSWORD=secret`
- **THEN** a VNC viewer on port 5900 that supports Apple Remote Desktop authentication connects with `doro` and `secret`

#### Scenario: Extra Xvnc arguments
- **WHEN** `XVNC_ARGS="-ZlibLevel 1 -CompareFB 0"` is set
- **THEN** the running Xvnc command line ends with `-ZlibLevel 1 -CompareFB 0`

#### Scenario: Extra x11vnc arguments
- **WHEN** `X11VNC_ARGS="-multiptr"` is set
- **THEN** the desktop starts and no process gets `-multiptr`

### Requirement: Screen resolution
`RESOLUTION=WxH` SHALL set a fixed screen size and disable automatic resizing by the web client. Without it the initial size SHALL be 1024x768 and the web client MAY resize it. Widths and heights outside 1..8192 SHALL be rejected at startup. A resize SHALL change the size of the running screen, keeping the desktop session, its windows and VNC connections: through RANDR in the X11 flavors, through the output mode of the headless output in the `labwc` flavor, and through the size of GNOME Shell's virtual monitor in `gnome` on `ubuntu:26.04`. Only when that fails SHALL the runtime restart the display group at the new size. VNC clients SHALL NOT be able to change the screen size themselves.

#### Scenario: Fixed resolution
- **WHEN** the container starts with `RESOLUTION=1920x1080`
- **THEN** the screen is 1920x1080 and `/api/state` reports `fixedResolution: true`

#### Scenario: Windows stay open
- **WHEN** a terminal window is open and the screen is resized from 1024x768 to 1600x900 and then to 900x600
- **THEN** the same terminal window exists after each resize and the panel spans the new width

#### Scenario: GNOME on Wayland resize
- **WHEN** a terminal window is open in `gnome` on `ubuntu:26.04` and `/api/reset?w=1600&h=900` is called
- **THEN** the same `gnome-shell` process and terminal window remain, the top bar spans 1600 pixels, and VNC clients and WebRTC peers receive the new size without reconnecting

### Requirement: Secrets are not inherited
`PASSWORD`, `VNC_PASSWORD`, `WEB_PASSWORD` and `HTTP_PASSWORD` SHALL NOT appear in the environment of any process started by the runtime.

#### Scenario: Desktop shell environment
- **WHEN** the container runs with all four variables set and a terminal is opened on the desktop
- **THEN** `env` in that terminal lists none of the four variables

### Requirement: Extra supervised programs
The runtime SHALL read `[program:<name>]` sections from `/etc/supervisor/conf.d/*.conf` and supervise each program with the keys `command`, `user`, `directory`, `environment`, `priority` and `autostart`. These programs SHALL get `DISPLAY=:1` in the X11 flavors, and in the Wayland flavors (`labwc`, and `gnome` on `ubuntu:26.04`) `WAYLAND_DISPLAY`, `XDG_RUNTIME_DIR` and `DBUS_SESSION_BUS_ADDRESS` of the desktop session and Xwayland's `DISPLAY`. Unknown keys SHALL be ignored with a warning.

#### Scenario: Mounted program definition
- **WHEN** a file `/etc/supervisor/conf.d/clock.conf` contains `[program:clock]` with `command=/usr/bin/xclock`
- **THEN** an xclock window appears on the desktop and is restarted if it is closed

#### Scenario: Extra program on labwc
- **WHEN** the `labwc` image runs with a mounted `[program:term]` whose command is `foot`
- **THEN** a foot window appears on the labwc desktop

#### Scenario: Extra program on GNOME on Wayland
- **WHEN** a `gnome` image on `ubuntu:26.04` runs with a mounted `[program:term]` whose command is `gnome-terminal --wait`
- **THEN** a terminal window appears on the GNOME desktop

### Requirement: Graceful shutdown
On SIGTERM or SIGINT the runtime SHALL stop all supervised programs, sending SIGTERM to each process group and SIGKILL to groups still alive after 5 seconds, and then exit with status 0.

#### Scenario: docker stop
- **WHEN** `docker stop` is run on a running container
- **THEN** the container exits within 10 seconds with exit code 0

### Requirement: GNOME session
For the `gnome` flavor the runtime SHALL start a system D-Bus daemon and the GNOME session as `USER` without systemd or logind, and the session SHALL reach a running GNOME Shell without the "Oh no! Something has gone wrong" screen. On `ubuntu:24.04` and `debian:13` the session runs on display `:1`. On `ubuntu:26.04` GNOME Shell SHALL run as a headless Wayland compositor with the Ubuntu session mode, and SHALL start the Ubuntu dock and desktop icons. Screen lock and the idle blank screen SHALL be off by default. Resizing through `/api/reset` SHALL change the size of the running session: GNOME Shell keeps running with its windows, and the top bar and the dock move to the new size.

#### Scenario: Start
- **WHEN** a `gnome` container starts
- **THEN** within 60 seconds `gnome-shell` is running, the container is healthy and the browser client shows the shell

#### Scenario: Resize
- **WHEN** the browser client opens in a 1272x902 viewport
- **THEN** the screen becomes 1272x902 and the same `gnome-shell` process keeps running at that size

#### Scenario: Non-root user
- **WHEN** a `gnome` container starts with `USER=doro PASSWORD=pw`
- **THEN** `gnome-shell` runs as `doro`

#### Scenario: No lock on Wayland
- **WHEN** a `gnome` container on `ubuntu:26.04` is left without input for 20 minutes
- **THEN** the browser client still shows the unlocked desktop

### Requirement: Clipboard bridge
`vncd` SHALL keep the gateway's clipboard text in sync with the desktop clipboard.

In the X11 flavors `vncd` SHALL connect to the X display `:1` and follow the X `CLIPBOARD` selection. When another X client takes `CLIPBOARD`, `vncd` SHALL read it as `UTF8_STRING`, or as `STRING` decoded as Latin-1 when the owner does not offer `UTF8_STRING`, including `INCR` transfers, and publish it to the gateway. When the gateway receives text from a browser, `vncd` SHALL take ownership of `CLIPBOARD` and `PRIMARY` and serve the text for the targets `TARGETS`, `UTF8_STRING`, `STRING`, `TEXT` and `text/plain;charset=utf-8`. Xvnc handles the clipboard for VNC viewers on port 5900 itself.

In the `labwc` flavor `vncd` SHALL follow the Wayland clipboard through the data-control protocol, read new selections as `text/plain;charset=utf-8` and publish them, and SHALL set both the clipboard and the primary selection to text from the browser.

In `gnome` on `ubuntu:26.04` `vncd` SHALL follow and set the clipboard through Mutter's remote desktop session as `text/plain;charset=utf-8`. The VNC server in `vncd` SHALL also exchange clipboard text with VNC clients: Latin-1 with the RFB cut text messages, and UTF-8 with clients that announce the Extended Clipboard pseudo-encoding.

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

#### Scenario: Browser text on GNOME on Wayland
- **WHEN** the gateway receives `{"text":"貼上 paste"}` in `gnome` on `ubuntu:26.04` and the user presses Ctrl+V in a gedit or Text Editor window
- **THEN** the window shows `貼上 paste`

#### Scenario: Desktop restart
- **WHEN** the display server restarts and a desktop application then copies `重啟` to the clipboard
- **THEN** clients of `/api/clipboard` receive `重啟`

### Requirement: UTF-8 locale
The desktop session and the programs it starts SHALL run with `LANG=C.UTF-8` unless the container is started with its own `LANG`, in which case that value SHALL be used.

#### Scenario: Default locale
- **WHEN** a container starts without `LANG`
- **THEN** `locale` in the desktop terminal reports `LANG=C.UTF-8`

#### Scenario: GNOME Terminal opens
- **WHEN** the Terminal icon in the dock of a `gnome` container is clicked
- **THEN** a GNOME Terminal window opens

#### Scenario: Own locale
- **WHEN** a container starts with `-e LANG=zh_TW.UTF-8` on an image that has that locale
- **THEN** the desktop session runs with `LANG=zh_TW.UTF-8`

### Requirement: X agent
`vncd` SHALL read the screen and inject input on the X display `:1` without external tools. Screenshots SHALL come from the root window. Pointer and keyboard input SHALL use the XTEST extension. Text SHALL be typed with the keycodes of the current keyboard map where they exist; characters without a keycode SHALL be typed through a spare keycode bound temporarily to their keysym, which SHALL be cleared again after the text is typed. Concurrent requests SHALL be performed one after another, never interleaved. After `/api/reset` restarts the X server, the next request SHALL work without restarting `vncd`.

#### Scenario: Keyboard map restored
- **WHEN** a client types `測試` and the request completes
- **THEN** `xmodmap -pke` on `:1` prints the same map as before the request

#### Scenario: After reset
- **WHEN** `/api/reset` restarts the desktop and a client then requests `/api/screenshot`
- **THEN** the response is a PNG of the new screen size

### Requirement: Sound server
In the Wayland flavors (`labwc`, and `gnome` on `ubuntu:26.04`) the runtime SHALL run PipeWire, WirePlumber and pipewire-pulse as the desktop user, so programs that use PulseAudio, PipeWire or ALSA through the PulseAudio plugin play to the `vncd` sink. The sound server SHALL NOT need `/dev/snd`.

#### Scenario: Sound without a device
- **WHEN** a `labwc` container, or a `gnome` container on `ubuntu:26.04`, without `/dev/snd` plays a sound with `paplay`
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
In the Wayland flavors `/api/type` SHALL type its text into the focused window, including characters outside the user's keyboard layout. In `labwc` it SHALL use a virtual keyboard, or the input method protocol when the focused program has text input enabled and labwc offers that protocol. In `gnome` on `ubuntu:26.04` it SHALL send characters of the keyboard layout as keysyms through Mutter's remote desktop session, and other characters through the GNOME Shell extension that `vncd` ships, which commits them through the shell's input method. Keys typed through VNC more than 50 ms before a request, and keys typed after it returns, SHALL arrive in order and with the user's layout. No character of the text SHALL be lost, whichever character comes first.

#### Scenario: Composed Chinese in Chromium
- **WHEN** Chromium on Wayland has a text field focused and a client posts `{"text":"中文輸入"}` to `/api/type`
- **THEN** the response is 200 and the field shows `中文輸入`

#### Scenario: Mixed with VNC keys
- **WHEN** the user types `ab` through VNC, the bridge posts `中文`, and the user types `cd` through VNC, in a terminal and in Chromium
- **THEN** each program shows `ab中文cd`

### Requirement: logind stand-in
In `gnome` on `ubuntu:26.04` `vncd` SHALL own `org.freedesktop.login1` on the system bus and answer the calls GNOME Shell and its helpers make: power and sleep capability queries SHALL report `na`, inhibitor requests SHALL return a valid file descriptor, and session and user lookups SHALL answer so that GNOME Shell keeps running. It SHALL NOT suspend, power off or reboot anything.

#### Scenario: Shell starts without systemd
- **WHEN** a `gnome` container on `ubuntu:26.04` starts
- **THEN** the GNOME Shell log has no JavaScript error about `org.freedesktop.login1` and the shell keeps running

#### Scenario: No power actions
- **WHEN** the user opens the system menu in the top bar
- **THEN** it offers no suspend, restart or power-off entry that acts on the container

### Requirement: VNC server for GNOME on Wayland
In `gnome` on `ubuntu:26.04` `vncd` SHALL serve RFB 3.8 on port 5900 with the security types None and VNC authentication, the Raw and ZRLE encodings, and the DesktopSize and ExtendedDesktopSize pseudo-encodings to announce size changes. The picture SHALL come from GNOME Shell's screen cast of its monitor, with the pointer drawn into the picture, and SHALL be sent only for changed regions. Key events SHALL be passed to GNOME Shell by keysym and pointer events by position and button, so the user's keyboard layout and modifier keys work. Requests from clients to change the screen size SHALL be refused. Several clients SHALL be able to connect at once.

#### Scenario: noVNC client
- **WHEN** a browser opens the web client with `?webrtc=0` on a `gnome` container on `ubuntu:26.04`
- **THEN** the GNOME desktop shows, and typing `ls` and Return in a terminal through noVNC runs the command

#### Scenario: Native viewer
- **WHEN** TigerVNC's `vncviewer` connects to port 5900 of the container
- **THEN** it shows the desktop, and a window dragged in the viewer moves on the desktop

#### Scenario: Idle desktop
- **WHEN** nothing changes on the screen for 10 seconds with one VNC client connected
- **THEN** the VNC server sends no framebuffer data in that time apart from answers to requests whose regions changed

### Requirement: GNOME on Wayland agent
In `gnome` on `ubuntu:26.04` `vncd` SHALL implement the agent operations with the same HTTP and MCP interface as the other flavors. Screenshots SHALL come from the screen cast. Pointer input SHALL be in screen pixels, and keys SHALL go through Mutter's remote desktop session. Text SHALL be typed as `/api/type` types it, Chinese included. The window list SHALL come from the GNOME Shell extension that `vncd` ships and report title, app ID as `class`, the active window, and position and size in screen pixels. After GNOME Shell restarts, the next request SHALL work without restarting `vncd`.

#### Scenario: Typing Chinese on GNOME
- **WHEN** a terminal has focus and a client sends `{"actions":[{"type":"type","text":"aA中文 hi!測"}]}` to `/api/input`, then presses `Return`
- **THEN** the terminal shows `aA中文 hi!測` on the command line

#### Scenario: Window list on GNOME
- **WHEN** a terminal and Chromium are open and a client requests `/api/windows`
- **THEN** both windows are listed with titles, app IDs and geometry inside the screen, one of them as `active`

### Requirement: Browser DevTools port
When the agent API is on, which it is unless `AGENT_API` is `false`, Chromium started on the desktop by any means (desktop menu, dock, terminal, or `vncd` for the Browser API) SHALL listen for the Chrome DevTools Protocol on 127.0.0.1:9222 and on no other address. When `AGENT_API` is `false`, Chromium SHALL start without a DevTools port. The runtime SHALL tell the Chromium wrapper through `DESKDUET_BROWSER_API=1` in the environment of the desktop session and of the extra supervised programs, and SHALL NOT set it when `AGENT_API` is `false`.

#### Scenario: Browser from the desktop menu
- **WHEN** the container runs without `AGENT_API` and the user starts Chromium from the desktop menu
- **THEN** `curl -s 127.0.0.1:9222/json/version` in a desktop terminal returns Chromium's version JSON, and nothing listens on port 9222 on the container's other addresses

#### Scenario: Agent API off
- **WHEN** the container runs with `AGENT_API=false` and the user starts Chromium
- **THEN** nothing listens on port 9222

### Requirement: Chromium closes cleanly at shutdown
When `vncd` shuts down and the agent API is on, it SHALL send the DevTools command `Browser.close` to the Chromium listening on 127.0.0.1:9222 and wait until the DevTools port is closed and no Chromium browser process remains, for at most 5 seconds, before stopping the desktop programs. When nothing listens on the port it SHALL go on at once.

#### Scenario: Cookie survives a restart
- **WHEN** the container runs with its home directory on a volume, a site sets a cookie with `Max-Age=86400` in Chromium, and the container is stopped with `docker stop` and started again
- **THEN** Chromium sends that cookie to the site again

#### Scenario: No Chromium running
- **WHEN** the container stops and no Chromium runs
- **THEN** shutdown does not wait for Chromium

### Requirement: Lean Chromium in the labwc flavor
In the `labwc` flavor, Chromium started on the desktop by any means SHALL run without a GPU process, with `--renderer-process-limit=1`, and without the Translate, MediaRouter, OptimizationHints and spare-renderer features. Other flavors SHALL start Chromium without these flags.

#### Scenario: No GPU process on labwc
- **WHEN** a `labwc` container opens three tabs on different sites in Chromium
- **THEN** `ps` shows no `--type=gpu-process`, and the pages render on the desktop

#### Scenario: Other flavors unchanged
- **WHEN** an `xfce4` container starts Chromium
- **THEN** Chromium runs a `--type=gpu-process` and its command line has no `--renderer-process-limit`
