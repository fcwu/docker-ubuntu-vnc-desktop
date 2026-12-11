# DeskDuet

English | [繁體中文](README.zh-TW.md)

[![ci](https://github.com/fcwu/deskduet/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/fcwu/deskduet/actions/workflows/ci.yml)

*A desktop for humans and AI, in harmony.*

DeskDuet is a Docker image with an Ubuntu or Debian desktop that a person uses in the browser while an AI agent drives it through an HTTP API or MCP; set `AGENT_API=true` for the agent. The desktop is Xfce, GNOME with the Ubuntu look, or labwc on Wayland.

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

- **Video and sound** in the browser with `labwc`, or `gnome` on Ubuntu 26.04, over WebRTC. Sound starts off: click the speaker button in the toolbar after each page load. See [Wayland desktops](#wayland-desktops-video-and-sound). The X11 images show the VNC picture only.
- **Agent API and MCP** for AI agents: screenshots, mouse, keyboard and the window list; see [Agent API and MCP](#agent-api-and-mcp).
- **Screen size follows the browser window.** Half a second after you stop resizing, the desktop takes the new size; open windows stay and the connection is kept. Turn off **Resize desktop with window** in the toolbar's Settings to keep the size, then use the **Fit desktop to window** button or open `/resize` to fit once. With several viewers and the setting on, the last window to change size wins. `RESOLUTION=1920x1080` fixes the size and disables both.
- **Copy files into the desktop** by dragging them from your file manager onto the desktop. They land in the desktop user's home directory, a taken name becomes `name (1).ext`, and the status bar shows the progress. Scripts can post a file: `curl -H 'Content-Type: application/octet-stream' --data-binary @report.pdf 'http://127.0.0.1:6080/api/upload?name=report.pdf'`.
- **Type Chinese, Japanese and Korean** with your own computer's input method: the candidate window appears next to the pointer and the chosen text goes into the focused desktop window. The desktop needs no input method of its own.
- **Clipboard** in both directions, with any Unicode text. Automatic sync needs HTTPS or `http://localhost`; otherwise use the clipboard button in the toolbar.
- **Chromium** on every image. Ubuntu's own `chromium` package installs a snap, which does not run in a container, so Ubuntu images take the deb build from the [xtradeb PPA](https://launchpad.net/~xtradeb/+archive/ubuntu/apps).
- **HTTPS and sub-paths** through a reverse proxy; see [Running behind a reverse proxy](#running-behind-a-reverse-proxy).
- **Extra programs** started and restarted with the desktop; see [Extra programs](#extra-programs).

## Environment variables

The container works without any settings. Passwords, a non-root user, a fixed screen size and the other options are set with environment variables: pass them with `-e` and combine as many as you need.

```shell
docker run -p 6080:80 \
  -e USER=doro -e PASSWORD=secret \
  -e WEB_PASSWORD=webpass -e RESOLUTION=1920x1080 \
  -v /dev/shm:/dev/shm ghcr.io/fcwu/deskduet
```

| Variable | Default | Meaning |
|----------|---------|---------|
| `USER` | `root` | Desktop user, created on first start with `sudo` rights; the desktop runs as this user |
| `PASSWORD` | `ubuntu` | Password of `USER` (not used for root) |
| `WEB_PASSWORD` | | Password of the web client and the HTTP API; see [Passwords](#passwords) |
| `HTTP_PASSWORD` | | Older name of `WEB_PASSWORD`, still accepted; `WEB_PASSWORD` wins when both are set |
| `VNC_PASSWORD` | | Password for VNC viewers on port 5900 only; see [Passwords](#passwords) |
| `RESOLUTION` | follows the browser window | Fixed screen size such as `1920x1080`; see [Features](#features) |
| `HTTP_PORT` | `80` | Port of the web client inside the container |
| `RELATIVE_URL_ROOT` | | Serve under `/<prefix>/` as well; see [Serving under a sub-path](#serving-under-a-sub-path) |
| `LANG` | `C.UTF-8` | Locale of the desktop; set another UTF-8 locale if the image has it |
| `XVNC_ARGS` | | Extra [Xvnc](https://tigervnc.org/doc/Xvnc.html) arguments, e.g. `-ZlibLevel 1`; ignored with a warning on Wayland |
| `AGENT_API` | `false` | `true` serves screenshots, input, the MCP endpoint and Chromium's DevTools protocol for AI agents; see [Agent API and MCP](#agent-api-and-mcp) |
| `WEBRTC_PORT` | `8443` | Wayland only: UDP port of the WebRTC stream; publish it with `-p 8443:8443/udp` |
| `WEBRTC_HOST` | host of the page URL | Wayland only: address browsers send the WebRTC stream to; see [Wayland desktops](#wayland-desktops-video-and-sound) |
| `VNCD_LOG` | `info` | Log filter of `vncd`, e.g. `debug` |

`PASSWORD`, `VNC_PASSWORD`, `WEB_PASSWORD` and `HTTP_PASSWORD` are removed from the environment of every process in the desktop.

### Passwords

`WEB_PASSWORD` guards the page, the VNC WebSocket and every `/api/` path. The browser shows a DeskDuet login page; after the password the desktop opens with no other prompt. The session lasts until it is unused for 7 days, until "Log out" in the toolbar settings, or until the container restarts.

- Scripts and agents send the password itself: `Authorization: Bearer <password>`. HTTP basic authentication with any user name also works, e.g. `curl -u x:<password>`.
- After a wrong password the answer waits 1 second. After 10 wrong passwords within 15 minutes from one address, that address gets `429 Too Many Requests` until the 15 minutes are over. Behind a reverse proxy every client has the proxy's address, so one client guessing locks out the others for that time.
- Without `WEB_PASSWORD`, anyone who reaches the port can use the desktop, and `vncd` logs a warning at start.

`VNC_PASSWORD` is only for VNC viewers that connect to port 5900, which is not published unless you add `-p 5900:5900`. VNC authentication uses only the first 8 characters and old DES encryption, so keep port 5900 unpublished or bind it to localhost (`-p 127.0.0.1:5900:5900`) and reach it over SSH. The web client never asks for `VNC_PASSWORD`: `vncd` logs in to the VNC server itself.

## Wayland desktops: video and sound

`labwc` and `gnome` on Ubuntu 26.04 stream the desktop as H.264 video with Opus sound over WebRTC, with no sound device or kernel module on the host. Keyboard and mouse still go through VNC. Publish the WebRTC UDP port next to the web port, open the page and click the speaker button in the toolbar to turn the sound on:

```shell
docker run -p 6080:80 -p 8443:8443/udp ghcr.io/fcwu/deskduet:<version>-ubuntu-26.04-labwc
```

`labwc` is the light choice: the [labwc](https://labwc.github.io) compositor with a waybar panel, the foot terminal and Chromium, about 80 MiB at idle. `gnome` on 26.04 is the full Ubuntu Desktop session of GNOME Shell 50, about 950 MiB at idle because GNOME Shell draws in software.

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

With `AGENT_API=true` the container is a desktop for AI agents: they can take screenshots, click, type and list windows over HTTP or [MCP](https://modelcontextprotocol.io), with no VNC client and no `xdotool` in the image. Agents that read [Agent Skills](https://docs.claude.com/en/docs/agents-and-tools/agent-skills/overview) can load [skills/deskduet](skills/deskduet/SKILL.md), which tells them how to start, connect to and share a desktop. Install it with the [skills](https://github.com/vercel-labs/skills) CLI:

```shell
npx skills add fcwu/deskduet --skill deskduet
```

```shell
docker run -p 6080:80 -e AGENT_API=true -e WEB_PASSWORD=secret \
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

The MCP tools are `screenshot`, `click`, `move`, `drag`, `scroll`, `key`, `type` and `list_windows`. The same operations as plain HTTP:

```shell
curl -H 'Authorization: Bearer secret' -o screen.png 'http://localhost:6080/api/screenshot?max_width=1280'
curl -H 'Authorization: Bearer secret' -H 'Content-Type: application/json' http://localhost:6080/api/input -d '{"actions": [
  {"type": "click", "x": 640, "y": 400},
  {"type": "type", "text": "中文 hello"},
  {"type": "key", "keys": "ctrl+s"}
]}'
curl -H 'Authorization: Bearer secret' http://localhost:6080/api/windows
```

- Coordinates are screen pixels. A scaled screenshot reports the real size in `X-Screen-Width`/`X-Screen-Height` (HTTP) or in its text (MCP).
- Actions: `move`, `click` (`button`, `count`), `down`/`up`, `drag` (`from`, `to`), `scroll` (`dx`, `dy` in wheel clicks), `key` (xdotool names such as `Return`, `ctrl+shift+t`, `super`), `type` (any UTF-8 text) and `wait` (`ms`). A request is checked as a whole before anything runs.
- The agent API controls the desktop like a VNC viewer does. Set `WEB_PASSWORD` whenever the port is reachable from other machines or from a browser you use for other sites. Requests from other web sites are refused.

### Browser API

With `AGENT_API=true` the Chromium on the desktop also speaks the [Chrome DevTools Protocol](https://chromedevtools.github.io/devtools-protocol/) (CDP), at `/api/browser` on the web port. Browser tools such as Playwright then work with page structure and element references instead of pixels, in the same window the person watches.

Add [Playwright MCP](https://github.com/microsoft/playwright-mcp) next to the desktop's own MCP server:

```shell
claude mcp add browser -- npx @playwright/mcp@latest \
  --cdp-endpoint http://localhost:6080/api/browser \
  --cdp-header "Authorization: Bearer secret"
```

Or connect from a Playwright script:

```js
const browser = await chromium.connectOverCDP('http://localhost:6080/api/browser', {
  headers: { Authorization: 'Bearer secret' },
});
```

- When Chromium is not running, the first request starts it on the desktop. If a Chromium that was started some other way is already open and the answer is 503, close it and try again.
- Chromium listens on 127.0.0.1:9222 inside the container only; agents reach it through the web port with the web password.
- CDP controls the whole browser, including the cookies and saved passwords of its profile.

## Troubleshooting and FAQ

1. Chromium crashes: give the container more shared memory with `-v /dev/shm:/dev/shm` or `--shm-size 2g`, https://github.com/fcwu/deskduet/issues/112
2. `docker pull` reports `manifest unknown`: add a release version to the tag, e.g. `7.0.0-ubuntu-26.04-xfce4`.
3. Run a program at login: put a `.desktop` file in `~/.config/autostart` of the desktop user, or use an [extra program](#extra-programs).

## License

See the LICENSE file for details.
