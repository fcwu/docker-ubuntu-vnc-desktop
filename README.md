# DeskDuet

English | [繁體中文](README.zh-TW.md)

[![ci](https://github.com/fcwu/deskduet/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/fcwu/deskduet/actions/workflows/ci.yml)

*A desktop for humans and AI, in harmony.*

DeskDuet puts an Ubuntu or Debian desktop in a Docker container and opens it in your browser. Look in whenever you like: the Wayland desktops stream video and sound, and you can take the mouse at any moment.

Your AI agent works on the same desktop at the same time, through MCP or an HTTP API: screenshots, mouse, keyboard, and the browser through the DevTools protocol. You see every click it makes.

The desktop is Xfce, GNOME with the Ubuntu look, or labwc on Wayland.

DeskDuet was called `docker-ubuntu-vnc-desktop` until 6.x. Those images stay at `ghcr.io/fcwu/docker-ubuntu-vnc-desktop` and get no updates; pull `ghcr.io/fcwu/deskduet` instead.

The container runs one Rust program, `vncd`, as its entrypoint. It starts the VNC server and the desktop, keeps them running, and serves the browser client, the VNC WebSocket bridge and a small HTTP API. See [ARCHITECTURE.md](ARCHITECTURE.md).

<!-- @import "[TOC]" {cmd="toc" depthFrom=2 depthTo=2 orderedList=false} -->

<!-- code_chunk_output -->

- [Quick Start](#quick-start)
- [Features](#features)
- [Environment variables](#environment-variables)
- [Wayland desktops: video and sound](#wayland-desktops-video-and-sound)
- [Running behind a reverse proxy](#running-behind-a-reverse-proxy)
- [Extra programs](#extra-programs)
- [Agent API and MCP](#agent-api-and-mcp)
- [Troubleshooting and FAQ](#troubleshooting-and-faq)
- [License](#license)

<!-- /code_chunk_output -->

## Quick Start

Run the container and open port `6080`:

```shell
docker run -p 6080:80 -v /dev/shm:/dev/shm ghcr.io/fcwu/deskduet
```

Browse http://127.0.0.1:6080/

<img src="screenshots/ubuntu-26.04-xfce4.jpg" width=700/>

The toolbar floats at the top center of the page. It slides away two seconds after the pointer leaves it and leaves a small handle; touch the handle with the pointer to bring it back, or click the pin to keep it. Two settings there:

- **Sound starts off.** In `labwc` and `gnome` on Ubuntu 26.04, click the orange speaker button to hear the desktop; the page starts muted every time it opens. The button appears once the WebRTC picture is playing. The other images have no sound.
- **The desktop follows the browser window size.** To keep its size, turn off **Resize desktop with window** in Settings (the gear); the browser remembers the choice.

### Image tags

Images are published to `ghcr.io/fcwu/deskduet` for `linux/amd64` and `linux/arm64`. Each release publishes the tags `<version>-<base>-<flavor>`; `<version>` and `latest` are `<version>-ubuntu-26.04-xfce4` of the newest release.

| Base | Tags |
|------|------|
| Ubuntu 26.04 | `<version>-ubuntu-26.04-xfce4`, `<version>-ubuntu-26.04-gnome`, `<version>-ubuntu-26.04-labwc` |
| Ubuntu 24.04 | `<version>-ubuntu-24.04-xfce4`, `<version>-ubuntu-24.04-gnome` |
| Debian 13 | `<version>-debian-13-xfce4`, `<version>-debian-13-gnome` |

Every tag except `latest` starts with a release version, e.g. `7.0.0-ubuntu-26.04-xfce4`. To build an image yourself, see [DEVELOPMENT.md](DEVELOPMENT.md#build-and-run).

Pick the flavor by what you need:

| Flavor | Desktop | Display | Video and sound | Idle memory |
|--------|---------|---------|-----------------|-------------|
| `xfce4` | Xfce | X11 | no | about 130 MiB |
| `gnome` on 24.04 and Debian 13 | GNOME Shell | X11 | no | about 460 MiB |
| `labwc` | labwc with waybar, light | Wayland | yes, over WebRTC | about 80 MiB |
| `gnome` on 26.04 | Ubuntu Desktop (GNOME Shell 50) | Wayland | yes, over WebRTC | about 950 MiB |

Memory was measured on arm64. On Ubuntu, `gnome` looks like a fresh Ubuntu Desktop install: Yaru, the Ubuntu wallpaper and the dock. Power management and screen lock are not available, as the container has no systemd or logind.

<img src="screenshots/ubuntu-24.04-gnome.jpg" width=700/>

## Features

- **Video and sound** over WebRTC on `labwc` and Ubuntu 26.04 `gnome`; see [Wayland desktops](#wayland-desktops-video-and-sound).
- **Agent API and MCP**: screenshots, mouse, keyboard, windows and the browser; see [Agent API and MCP](#agent-api-and-mcp).
- **Screen size follows the browser window**, or stays fixed with `RESOLUTION=1920x1080`.
- **Drag files onto the desktop** to copy them into the user's home directory.
- **Type Chinese, Japanese and Korean** with your own computer's input method.
- **Clipboard** in both directions; automatic sync needs HTTPS or `localhost`.
- **Chromium** on every image.
- **HTTPS and sub-paths** through a reverse proxy; see [Running behind a reverse proxy](#running-behind-a-reverse-proxy).
- **Extra programs** started and restarted with the desktop; see [Extra programs](#extra-programs).

## Environment variables

The container works without any settings. To put a desktop on your network behind a password and work in it as your own user instead of root:

```shell
docker run -d -p 6080:80 \
  -e WEB_PASSWORD=web-secret \
  -e USER=doro -e PASSWORD=sudo-secret \
  -v /dev/shm:/dev/shm ghcr.io/fcwu/deskduet
```

| Variable | Default | Meaning |
|----------|---------|---------|
| `USER` | `root` | Desktop user, created on first start with `sudo` rights; the desktop runs as this user |
| `PASSWORD` | `ubuntu` | Password of `USER`, for `sudo`; not used for root |
| `LANG` | `C.UTF-8` | Locale of the desktop; set another UTF-8 locale if the image has it |
| `WEB_PASSWORD` | | Password of the web client and the HTTP API; see [Passwords](#passwords) |
| `HTTP_PORT` | `80` | Port of the web client inside the container |
| `RELATIVE_URL_ROOT` | | Serve under `/<prefix>/` as well; see [Serving under a sub-path](#serving-under-a-sub-path) |
| `AGENT_API` | `true` | `false` turns off the screenshot, input, MCP and browser endpoints for AI agents; see [Agent API and MCP](#agent-api-and-mcp) |
| `RECORD` | `agent` | Record the screen around input: `agent` for agent input, `all` for the person's input too, `off` for nothing; see [Activity log](#activity-log) |
| `RECORD_TEXT` | `false` | `true` stores typed text in the activity log; otherwise only how many characters were typed |
| `ACTION_LOG_DIR` | | Also write the activity log to this directory as `<seq>.json` and `<seq>.jpg` |
| `RESOLUTION` | follows the browser window | Fixed screen size such as `1920x1080` |
| `VNC_PASSWORD` | | Password for VNC viewers on port 5900 only; see [Passwords](#passwords) |
| `XVNC_ARGS` | | Extra [Xvnc](https://tigervnc.org/doc/Xvnc.html) arguments, e.g. `-ZlibLevel 1`; ignored with a warning on Wayland |
| `WEBRTC_PORT` | `8443` | Wayland only: UDP port of the WebRTC stream; publish it with `-p 8443:8443/udp` |
| `WEBRTC_HOST` | host of the page URL | Wayland only: address browsers send the WebRTC stream to; see [Wayland desktops](#wayland-desktops-video-and-sound) |
| `VNCD_LOG` | `info` | Log filter of `vncd`, e.g. `debug` |

`PASSWORD`, `WEB_PASSWORD` and `VNC_PASSWORD` are removed from the environment of every process in the desktop.

### Passwords

`WEB_PASSWORD` guards the page, the VNC WebSocket and every `/api/` path. Browsers get a login page; scripts and agents send `Authorization: Bearer <password>`. Without it, anyone who reaches the port controls the desktop.

`VNC_PASSWORD` is for VNC viewers on port 5900 only. VNC uses just its first 8 characters with weak encryption, so keep port 5900 unpublished or bound to `127.0.0.1`.

## Wayland desktops: video and sound

`labwc` and `gnome` on Ubuntu 26.04 stream the desktop as H.264 video with Opus sound over WebRTC, with no sound device or kernel module on the host. Keyboard and mouse still go through VNC. Publish the WebRTC UDP port next to the web port, open the page and click the speaker button in the toolbar to turn the sound on:

```shell
docker run -p 6080:80 -p 8443:8443/udp ghcr.io/fcwu/deskduet:<version>-ubuntu-26.04-labwc
```

`labwc` is the light choice: the [labwc](https://labwc.github.io) compositor with a waybar panel, the foot terminal and Chromium, about 80 MiB at idle. To save memory its Chromium has no WebGL and draws in software. `gnome` on 26.04 is the full Ubuntu Desktop session of GNOME Shell 50, about 950 MiB at idle because GNOME Shell draws in software.

<img src="screenshots/ubuntu-26.04-labwc.jpg" width=700/>

- One UDP port, `8443`, serves every viewer; to use another, set `WEBRTC_PORT` and publish that one. If the browser cannot reach it within 5 seconds, the page shows the VNC picture instead. `?webrtc=0` uses VNC only.
- Behind a reverse proxy, set `WEBRTC_HOST` to an address of the Docker host that browsers can reach, since proxies do not forward UDP. There is no TURN server.
- In `labwc` with `VNC_PASSWORD`, VNC viewers on port 5900 also ask for a user name: the desktop user, `root` unless `USER` is set. The viewer has to support Apple Remote Desktop authentication. In `gnome` on 26.04 only the first 8 characters of `VNC_PASSWORD` count.
- In `labwc`, `/api/windows` gives no window position or size, because Wayland does not tell other programs where windows are.
- GNOME Files does not run as root: set `USER` to use it.

## Running behind a reverse proxy

The container serves plain HTTP only. For HTTPS, put a reverse proxy in front of it that terminates TLS and forwards everything, including WebSocket upgrades (`/websockify` and `/api/clipboard`), to the HTTP port.

The browser's automatic clipboard sync needs HTTPS or `http://localhost`, so remote users should put the desktop behind the TLS proxy.

**Caddy** obtains and renews certificates by itself and forwards WebSocket upgrades by default. A `Caddyfile` for a desktop container reachable as `desktop:80`:

```
desktop.example.com {
	reverse_proxy desktop:80
}
```

For a local test, use `localhost` as the site address and add `tls internal` to get a self-signed certificate.

![The desktop over HTTPS through Caddy](screenshots/reverse-proxy-caddy-https.jpg)

**nginx** needs the upgrade headers forwarded explicitly, and long timeouts for idle VNC and `/api/state` connections:

```nginx
map $http_upgrade $connection_upgrade {
    default upgrade;
    ''      close;
}

server {
    listen 443 ssl;
    server_name desktop.example.com;
    ssl_certificate     /etc/nginx/ssl/desktop.crt;
    ssl_certificate_key /etc/nginx/ssl/desktop.key;

    location / {
        proxy_pass http://127.0.0.1:6080;
        proxy_http_version 1.1;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection $connection_upgrade;
        proxy_set_header Host $host;
        proxy_read_timeout 1d;
        proxy_buffering off;
    }
}
```

**Cloudflare Tunnel** (`cloudflared`) needs no certificate or open port: point a public hostname at the container's HTTP service, for example `http://desktop:80`. WebSockets pass through without extra settings. Protect the hostname with Cloudflare Access or `WEB_PASSWORD`, since the desktop is otherwise open to anyone with the URL.

### Serving under a sub-path

To serve the desktop under a sub-path such as `https://example.com/desk/`, set `RELATIVE_URL_ROOT` to the path without leading or trailing slashes, and have the proxy forward `/desk/` unchanged, without stripping the prefix:

```shell
docker run -p 6080:80 -e RELATIVE_URL_ROOT=desk ghcr.io/fcwu/deskduet
```

The desktop is then at `http://127.0.0.1:6080/desk/` as well as at the root.

## Extra programs

Programs in `[program:<name>]` sections of `/etc/supervisor/conf.d/*.conf` are started after the desktop and restarted when they exit. Supported keys: `command`, `user`, `directory`, `environment`, `priority`, `autostart`. `DISPLAY=:1` is set for them; on Wayland they get `WAYLAND_DISPLAY` and Xwayland's `DISPLAY=:0` instead, and in GNOME on Wayland also `XAUTHORITY`.

```ini
[program:clock]
command=/usr/bin/xclock
user=doro
```

```shell
docker run -p 6080:80 -e USER=doro -v ${PWD}/clock.conf:/etc/supervisor/conf.d/clock.conf ghcr.io/fcwu/deskduet
```

To run a command once when the desktop starts, put a `.desktop` file in `~/.config/autostart` of the desktop user.

## Agent API and MCP

AI agents can take screenshots, click, type and list windows over HTTP or [MCP](https://modelcontextprotocol.io), with no VNC client and no `xdotool` in the image.

```shell
docker run -p 6080:80 -e WEB_PASSWORD=secret \
  -v /dev/shm:/dev/shm ghcr.io/fcwu/deskduet
```

Add it to Claude Code as an MCP server:

```shell
claude mcp add --transport http desktop http://localhost:6080/api/mcp \
  --header "Authorization: Bearer secret"
```

Then ask Claude in plain words. Some things to try:

- "Take a screenshot of the desktop and tell me what is open."
- "Open a terminal, run `uname -a` and `df -h /`, and tell me the output."
- "Open Chromium, go to https://example.com, scroll to the bottom and tell me the link text."
- "Drag the Chromium window to the bottom right of the screen."
- "Open http://host.docker.internal:3000 in Chromium, sign up with a test account and tell me if any page looks broken." (`host.docker.internal` is the Docker host; on Linux add `--add-host host.docker.internal:host-gateway` to `docker run`.)

The MCP tools are `screenshot`, `click`, `move`, `drag`, `scroll`, `key`, `type`, `list_windows` and `wait`. The same operations as plain HTTP:

```shell
curl -H 'Authorization: Bearer secret' -o screen.png 'http://localhost:6080/api/screenshot?max_width=1280'
curl -H 'Authorization: Bearer secret' -H 'Content-Type: application/json' http://localhost:6080/api/input -d '{"actions": [
  {"type": "click", "x": 640, "y": 400},
  {"type": "type", "text": "中文 hello"},
  {"type": "key", "keys": "ctrl+s"}
]}'
curl -H 'Authorization: Bearer secret' http://localhost:6080/api/windows
curl -H 'Authorization: Bearer secret' -H 'Content-Type: application/json' http://localhost:6080/api/wait -d '{"until": "idle", "idle_ms": 1000}'
```

- Coordinates are screen pixels. A scaled screenshot reports the real size in `X-Screen-Width`/`X-Screen-Height` (HTTP) or in its text (MCP).
- Actions: `move`, `click` (`button`, `count`), `down`/`up`, `drag` (`from`, `to`), `scroll` (`dx`, `dy` in wheel clicks), `key` (xdotool names such as `Return`, `ctrl+shift+t`, `super`), `type` (any UTF-8 text) and `wait` (`ms`). A request is checked as a whole before anything runs.
- `wait` saves screenshots in a loop. `{"until": "change"}` returns as soon as the screen differs from the last screenshot, or from the screen when the call starts with `"since": "now"` or when there was no screenshot yet. `{"until": "idle", "idle_ms": 1000}` returns once the screen has not changed for that long, e.g. after a page load. Both stop at `timeout_ms`, 10000 by default and 60000 at most. `region` (`x`, `y`, `width`, `height`) watches part of the screen, such as a progress bar. The answer has `timed_out` and `changed`, and a screenshot only with `"screenshot": true`, scaled with `max_width`/`max_height`. A blinking cursor or the panel clock does not count as a change, and neither does a single typed character on the whole screen: watch a `region` around the field for that. Changes come from the display server, so a wait costs nothing while the screen is still.
- The agent API controls the desktop like a VNC viewer does. Set `WEB_PASSWORD` whenever the port is reachable from other machines or from a browser you use for other sites. Requests from other web sites are refused. Set `AGENT_API=false` to turn the agent API off.

MCP also has tools for commands, files and the clipboard, so an agent does not have to type into a terminal and read the answer from a screenshot:

- `exec` (`command`, `timeout_ms`, default 30000, at most 600000): runs `sh -c` as the desktop user in their home, with the desktop's `DISPLAY` or `WAYLAND_DISPLAY`, `XDG_RUNTIME_DIR` and session bus, so `xdotool`, `wlr-randr` or `notify-send` reach the desktop. Returns the exit code, stdout and stderr, each cut after 64 KiB with a note. On timeout the whole process group is killed. Output of programs left in the background is not waited for: start a window with `mousepad >/dev/null 2>&1 &`.
- `read_file` (`path`, `encoding`) and `write_file` (`path`, `content`, `encoding`): a file in the desktop user's home, up to 8 MiB. A relative path starts at the home. `encoding` is `text` (UTF-8, the default) or `base64` for binary files. Paths outside the home are refused, also through symlinks. Written files belong to the desktop user, and missing directories are created.
- `clipboard_get` and `clipboard_set` (`text`): the desktop clipboard as text, in every flavor. Text set here is also offered to the browsers that show the desktop.

`exec` can do what the desktop's own terminal can do. `AGENT_API=false` turns these tools off with the rest of the agent API.

While the user has paused the agent, `exec`, `write_file` and `clipboard_set` get the same "Paused by the user" error as the input tools; `read_file` and `clipboard_get` keep working.

### Watch and pause the agent

While an agent acts, the page draws its pointer with an "Agent" label and a ripple where it clicks, and the dock shows "Agent working" with the last action. Typed text shows as a count of characters, never as the text.

Click "Pause agent" in the dock to stop all agents without closing their sessions. While paused, `/api/input`, `/api/type` and the MCP input tools answer `423 Locked` with "Paused by the user"; MCP clients get it as a tool error the model can read. Screenshots and the window list keep working, so the agent can see what you did. Click "Resume" to let it go on. To pause as soon as you use the desktop yourself, turn on "Pause agent when I take over" in the dock settings: moving the mouse, clicking, scrolling or typing on the desktop then pauses an agent that acted in the last 30 seconds.

`GET /api/state` reports `agentPaused` and the last action as `agentAction`. Scripts can pause with `POST /api/agent/pause` and `{"paused": true}`. The Browser API is not paused.

### Activity log

DeskDuet records what the screen showed around each input, so you can see afterwards what an agent did and why. Open it with the Activity button in the dock.

- Input opens a recording window. The screen just before the input is kept, then a sample every 500 ms is kept only when it differs from the last kept frame, and the screen 5 seconds after the last input is always kept. A blinking cursor or a clock does not count as a change.
- Each frame lists the inputs since the one before it, who made them, agent or person, and the agent's reason. Agents give the reason as `note` on `/api/input` or on any MCP tool:

```shell
curl -H 'Authorization: Bearer secret' -H 'Content-Type: application/json' http://localhost:6080/api/input -d '{
  "note": "open the login form",
  "actions": [{"type": "click", "x": 640, "y": 400}]}'
curl -H 'Authorization: Bearer secret' 'http://localhost:6080/api/actions?since=0'
curl -H 'Authorization: Bearer secret' -o frame.jpg http://localhost:6080/api/actions/12.jpg
```

- `RECORD=agent`, the default, records windows opened by agents only; `RECORD=all` also the person's clicks and keys; `RECORD=off` nothing.
- `RECORD` only sets the mode at start. Change it while the desktop runs with the buttons in the Activity panel or over HTTP; turning it off ends the current recording at once:

```shell
curl -H 'Authorization: Bearer secret' http://localhost:6080/api/record
curl -X PUT -H 'Authorization: Bearer secret' -H 'Content-Type: application/json' \
  http://localhost:6080/api/record -d '{"mode": "off"}'
```

- There is no MCP tool for the mode on purpose: an agent should not be able to turn off the record of its own actions.
- The MCP tools `exec`, `write_file` and `clipboard_set` count as agent input too. A file is listed by its path and size, never its content.
- Typed text, `exec` commands and clipboard text are not stored unless `RECORD_TEXT=true`, only their length, since `vncd` cannot tell a password from anything else. Frames show whatever was on the screen; they are behind the web password like everything else.
- The last 500 records, at most 64 MiB of frames, are kept in memory. Set `ACTION_LOG_DIR` to keep them on disk as well.
- `RECORD_AFTER_MS`, `RECORD_INTERVAL_MS` and `RECORD_THRESHOLD`, a percentage of changed pixels, tune the window; their defaults are `5000`, `500` and `0.1`.

### Browser API

The Chromium on the desktop also speaks the [Chrome DevTools Protocol](https://chromedevtools.github.io/devtools-protocol/) (CDP), at `/api/browser` on the web port. Browser tools then work with page structure and element references instead of pixels, in the same window the person watches. Three ways to use it:

| | Use it when | Web password |
|---|---|---|
| [Playwright MCP](https://github.com/microsoft/playwright-mcp) | the agent supports MCP, e.g. Claude Code | `Authorization` header |
| [agent-browser](https://github.com/vercel-labs/agent-browser) CLI | the agent only has a shell: scripts, `claude -p`, Codex | `token` in the WebSocket URL |
| CDP directly | your own code, e.g. Playwright or Puppeteer | `Authorization` header |

Playwright MCP gives the agent browser tools next to the desktop's own MCP server. Its answers carry a page snapshot, which costs more context:

```shell
claude mcp add browser -- npx @playwright/mcp@latest \
  --cdp-endpoint http://localhost:6080/api/browser \
  --cdp-header "Authorization: Bearer secret"
```

agent-browser is a shell command, so any agent can run it, and the agent asks for a snapshot only when it needs one. It cannot send headers and drops the path of an `http://` address, so pass the full WebSocket URL with the password as `token`:

```shell
WS=$(curl -s -H 'Authorization: Bearer secret' \
  http://localhost:6080/api/browser/json/version | jq -r .webSocketDebuggerUrl)
agent-browser --cdp "$WS?token=secret" open https://example.com
agent-browser snapshot
```

Without `WEB_PASSWORD`, `agent-browser --cdp http://localhost:6080` is enough. Publish the port on localhost only then: `-p 127.0.0.1:6080:80`.

Your own code connects like to any Chromium:

```js
const browser = await chromium.connectOverCDP('http://localhost:6080/api/browser', {
  headers: { Authorization: 'Bearer secret' },
});
```

- When Chromium is not running, the first request starts it on the desktop. If a Chromium that was started some other way is already open and the answer is 503, close it and try again.
- Chromium listens on 127.0.0.1:9222 inside the container only; agents reach it through the web port with the web password. The same paths are also served at the root (`/json/version`, `/devtools/...`) for clients that drop the path.
- `token` works only on these paths. It puts the password in shell history and process lists, so prefer the header where the client can send one.
- CDP controls the whole browser, including the cookies and saved passwords of its profile.

### Keeping browser logins

Chromium keeps cookies and logins in the desktop user's home directory, which is gone when the container is removed. Put the home directory on a volume to keep them: `/root`, or `/home/<USER>` when `USER` is set.

```shell
docker run -p 6080:80 -e WEB_PASSWORD=secret \
  -v deskduet-home:/root -v /dev/shm:/dev/shm ghcr.io/fcwu/deskduet
```

On `docker stop`, `vncd` closes Chromium through the DevTools protocol so it writes its cookies first. Stop the container with `docker stop`; `docker kill` skips that.

## Troubleshooting and FAQ

1. Chromium crashes: give the container more shared memory with `-v /dev/shm:/dev/shm` or `--shm-size 2g`, https://github.com/fcwu/deskduet/issues/112
2. `docker pull` reports `manifest unknown`: add a release version to the tag, e.g. `7.0.0-ubuntu-26.04-xfce4`.
3. Run a program at login: put a `.desktop` file in `~/.config/autostart` of the desktop user, or use an [extra program](#extra-programs).

## License

See the LICENSE file for details.
