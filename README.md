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
| `CONTROL` | `shared` | Who controls the desktop at start: `person`, `agent` or `shared`; see [Who controls the desktop](#who-controls-the-desktop) |
| `TOP_BAR` | | Show the top bar instead of the dock on every page, e.g. `action,logout`, or `none` for no controls; see [Top bar](#top-bar) |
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

### Who controls the desktop

The desktop is in one of three control modes:

| Mode | You | Agents |
|------|-----|--------|
| `person` | full control | input refused with `423 Locked`; screenshots, the window list and reads still work |
| `agent` | you watch; your first mouse movement, click, scroll or key press on the desktop switches to `person` at once | full control |
| `shared` | full control | full control, the default |

`CONTROL` sets the mode at start. `person` is the pause: "Pause agent" switches to `person` and "Resume" goes back to the mode it left. `GET /api/control` reads the mode and `PUT /api/control` with `{"mode": "agent"}` sets it, behind the web password like the rest of the API; `/api/state` reports it as `control`. There is no MCP tool for it, so an agent cannot give itself control.

While an agent drives in `agent` mode, recording of its input will be forced on once action recording lands; the top bar's recording dot shows it.

### Top bar

For a page that embeds DeskDuet, or a person who wants the control mode always in sight, the web client can show a bar at the top instead of the dock. It appears only when the page URL has `?bar=` or `TOP_BAR` is set, so the dock stays for everyone else. The bar always shows the control mode with a one-click switch for each mode and a recording dot. List the other items you want, separated by commas:

| Item | Shows |
|------|-------|
| `action` | the agent's last action |
| `pause` | Pause agent and Resume |
| `activity` | the recorded actions, once action recording lands |
| `clipboard` | the desktop's clipboard text |
| `fullscreen` | full screen |
| `logout` | log out, when `WEB_PASSWORD` is set |

For example `http://localhost:6080/?bar=action,clipboard,logout`, or `-e TOP_BAR=action,logout` for every page; the URL wins. `?bar=none` shows neither bar nor dock, for a host page that builds its own controls on the API.

Inside an `<iframe>` the bar is compact, and the host page can read and switch the mode with `postMessage`:

```html
<iframe id="desk" src="https://desk.example.com/?bar=action"
        allow="clipboard-read; clipboard-write; fullscreen"
        style="width: 100%; height: 720px; border: 0"></iframe>
<script>
  const desk = document.getElementById('desk');
  const origin = 'https://desk.example.com';
  window.addEventListener('message', (e) => {
    if (e.origin === origin && e.data.type === 'deskduet:state') {
      console.log('control:', e.data.control, 'recording:', e.data.recording);
    }
  });
  desk.addEventListener('load', () => {
    desk.contentWindow.postMessage({ type: 'deskduet:get' }, origin);
  });
  function giveToAgent() {
    desk.contentWindow.postMessage({ type: 'deskduet:control', mode: 'agent' }, origin);
  }
</script>
```

`deskduet:get` asks for the state and `deskduet:control` switches the mode. The answer and every later change arrive as `{"type": "deskduet:state", "control", "agentPaused", "recording", "agentAction"}`, sent only to the origin of the host page's last message. With `WEB_PASSWORD` the login cookie is `SameSite=Strict`, so the host page must be on the same site as DeskDuet, for example behind the same reverse proxy.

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
