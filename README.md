# docker-ubuntu-vnc-desktop

[![ci](https://github.com/fcwu/docker-ubuntu-vnc-desktop/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/fcwu/docker-ubuntu-vnc-desktop/actions/workflows/ci.yml)

docker-ubuntu-vnc-desktop is a Docker image to provide web VNC interface to access an Ubuntu or Debian desktop: Xfce, GNOME with the Ubuntu look, or labwc on Wayland.

The container runs a single Rust program, `vncd`, as its entrypoint. It starts the VNC server and the desktop (TigerVNC's Xvnc for Xfce and GNOME on X11, labwc and wayvnc for labwc, its own VNC server for GNOME on Wayland), keeps them running, and serves the browser client, the VNC WebSocket bridge and a small HTTP API. See [ARCHITECTURE.md](ARCHITECTURE.md).

<!-- @import "[TOC]" {cmd="toc" depthFrom=2 depthTo=2 orderedList=false} -->

<!-- code_chunk_output -->

- [Quick Start](#quick-start)
- [Environment variables](#environment-variables)
- [Wayland desktops with WebRTC](#wayland-desktops-with-webrtc)
- [Running behind a reverse proxy](#running-behind-a-reverse-proxy)
- [Screen Resolution](#screen-resolution)
- [Sound (Preview version and Linux only)](#sound-preview-version-and-linux-only)
- [Extra programs](#extra-programs)
- [Troubleshooting and FAQ](#troubleshooting-and-faq)
- [License](#license)

<!-- /code_chunk_output -->

## Quick Start

Run the docker container and access with port `6080`

```shell
docker run -p 6080:80 -v /dev/shm:/dev/shm ghcr.io/fcwu/docker-ubuntu-vnc-desktop
```

Browse http://127.0.0.1:6080/

<img src="screenshots/ubuntu-24.04-xfce4.jpg" width=700/>

### Image tags

Images are published to `ghcr.io/fcwu/docker-ubuntu-vnc-desktop` for `linux/amd64` and `linux/arm64`. Each release publishes the tags `<version>-<base>-<flavor>`; `<version>` and `latest` are `<version>-ubuntu-24.04-xfce4` of the newest release. The tags of release 5.0.0:

| Base | Tags |
|------|------|
| Ubuntu 24.04 | `5.0.0-ubuntu-24.04-xfce4`, `5.0.0-ubuntu-24.04-gnome` |
| Ubuntu 26.04 | `5.0.0-ubuntu-26.04-xfce4`, `5.0.0-ubuntu-26.04-gnome` |
| Debian 13 | `5.0.0-debian-13-xfce4`, `5.0.0-debian-13-gnome` |

The `gnome` flavor is GNOME Shell; on Ubuntu it has the look of a fresh Ubuntu Desktop install (Yaru, Ubuntu wallpaper and dock). Compressed, it is about 200 MB larger than `xfce4`, and at idle it uses about 460 MiB of memory against 130 MiB for `xfce4` (measured on arm64). GNOME 50 on Ubuntu 26.04 has no X11 session, so its `gnome` image runs on Wayland; see [Wayland desktops with WebRTC](#wayland-desktops-with-webrtc). Power management and screen lock are not available, as the container has no systemd or logind.

<img src="screenshots/ubuntu-24.04-gnome.jpg" width=700/>

The `labwc` flavor, a Wayland desktop streamed over WebRTC, is built on Ubuntu 26.04 only, as `<version>-ubuntu-26.04-labwc`; see [Wayland desktops with WebRTC](#wayland-desktops-with-webrtc).

Every `xfce4` tag and the X11 `gnome` tags have a `-video` variant, e.g. `5.0.0-ubuntu-24.04-xfce4-video`, that adds ffmpeg for [video mode](#sound-preview-version-and-linux-only). The tags ending in `-amd64` or `-arm64` are single-architecture build outputs. To build an image yourself, see [DEVELOPMENT.md](DEVELOPMENT.md#build-and-run).

Every tag except `latest` starts with a release version. If `docker pull` reports `manifest unknown` for a tag such as `ubuntu-24.04-xfce4`, add a version: `5.0.0-ubuntu-24.04-xfce4`.

Browser: Chromium on every image. Ubuntu's own `chromium` package installs a snap, which does not run in a container, so Ubuntu images take the deb build from the [xtradeb PPA](https://launchpad.net/~xtradeb/+archive/ubuntu/apps).

Images for Ubuntu 14.04 to 20.04 and armhf are no longer built. The old tags on Docker Hub `dorowu/ubuntu-desktop-lxde-vnc` (`focal`, `bionic`, `xenial`, `trusty`) stay available; their sources are at the tag [`archive/master`](https://github.com/fcwu/docker-ubuntu-vnc-desktop/tree/archive/master).

LXDE, LXQt and Debian 12 images are no longer built. Their last `lxde`, `lxqt` and `debian-12-*` tags on GHCR stay available but get no updates; switch to `xfce4` or `gnome`. `OPENBOX_ARGS` was removed with LXDE: use `~/.config/autostart` or an [extra program](#extra-programs) instead.

## Environment variables

The container works without any settings. Passwords, a non-root user, a fixed screen size, sound and the other features are turned on with environment variables: pass them with `-e` and combine as many as you need.

```shell
docker run -p 6080:80 -p 5900:5900 \
  -e USER=doro -e PASSWORD=secret \
  -e VNC_PASSWORD=vncpass -e RESOLUTION=1920x1080 \
  -v /dev/shm:/dev/shm ghcr.io/fcwu/docker-ubuntu-vnc-desktop
```

| Variable | Default | Meaning |
|----------|---------|---------|
| `USER` | `root` | Desktop user, created on first start with `sudo` rights; the desktop runs as this user |
| `PASSWORD` | `ubuntu` | Password of `USER` (not used for root) |
| `VNC_PASSWORD` | | Password for the web client and for VNC viewers, which connect to port 5900 (publish it with `-p 5900:5900`) |
| `HTTP_PASSWORD` | | Enables HTTP basic authentication on the web client, with user name `USER` |
| `RESOLUTION` | adapts to the browser | Fixed screen size such as `1920x1080`; see [Screen Resolution](#screen-resolution) |
| `HTTP_PORT` | `80` | Port of the web client inside the container |
| `RELATIVE_URL_ROOT` | | Serve under `/<prefix>/` as well; see [Serving under a sub-path](#serving-under-a-sub-path) |
| `LANG` | `C.UTF-8` | Locale of the desktop; set another UTF-8 locale if the image has it |
| `XVNC_ARGS` | | Extra [Xvnc](https://tigervnc.org/doc/Xvnc.html) arguments, e.g. `-ZlibLevel 1`; ignored with a warning on Wayland |
| `X11VNC_ARGS` | | Ignored since x11vnc was replaced by Xvnc; the container logs a warning. Use `XVNC_ARGS` |
| `ALSADEV` | | ALSA device for sound, e.g. `hw:2,0`; see [Sound](#sound-preview-version-and-linux-only) |
| `AGENT_API` | `false` | `true` serves screenshots, input and the MCP endpoint for AI agents; see [Agent API and MCP](#agent-api-and-mcp) |
| `WEBRTC_PORT` | `8443` | Wayland only: UDP port of the WebRTC stream; publish it with `-p 8443:8443/udp` |
| `WEBRTC_HOST` | host of the page URL | Wayland only: address browsers send the WebRTC stream to; see [Wayland desktops with WebRTC](#wayland-desktops-with-webrtc) |
| `VNCD_LOG` | `info` | Log filter of `vncd`, e.g. `debug` |

`PASSWORD`, `VNC_PASSWORD` and `HTTP_PASSWORD` are removed from the environment of every process in the desktop.

## Wayland desktops with WebRTC

The `labwc` flavor runs the [labwc](https://labwc.github.io) Wayland compositor with a waybar panel, the foot terminal and Chromium as a Wayland program. It is the light Wayland desktop: programs use the Yaru theme and the Ubuntu font, and at idle it uses about 80 MiB of memory (measured on arm64). For the full Ubuntu Desktop, use `gnome`. X11 programs run through Xwayland. The browser gets the screen as an H.264 video with sound over WebRTC; keyboard and mouse still go through VNC.

```shell
docker run -p 6080:80 -p 8443:8443/udp ghcr.io/fcwu/docker-ubuntu-vnc-desktop:<version>-ubuntu-26.04-labwc
```

Browse http://127.0.0.1:6080/ and click the speaker button in the noVNC control bar to hear the desktop.

<img src="screenshots/ubuntu-26.04-labwc.jpg" width=700/>

- The stream uses one UDP port, `8443`, for every viewer. Publish it with `-p 8443:8443/udp`; to use another port, set `WEBRTC_PORT` and publish that one. If the browser cannot reach the port within 5 seconds, it shows the VNC picture instead, so the desktop still works.
- The browser sends the stream to the host name of the page URL. Behind a reverse proxy that host is the proxy, which does not forward UDP: set `WEBRTC_HOST` to an address of the Docker host that browsers can reach, or publish the UDP port on the proxy machine. There is no TURN server, so networks that block UDP get the VNC picture.
- Open the page with `?webrtc=0` to use VNC only.
- With `VNC_PASSWORD` set, wayvnc asks VNC viewers for a user name as well: it is the desktop user, `root` unless `USER` is set. The web client fills it in and asks only for the password.
- Live resize, the clipboard, typing with your own input method, file drop and the agent API work as in the other flavors. In `/api/windows` and the MCP `list_windows` tool, the window position and size are `null`, because Wayland does not tell other programs where windows are.
- Video mode (`?video`, `/api/live.flv`) is not available; WebRTC replaces it.

The `gnome` image on Ubuntu 26.04 is the Ubuntu Desktop session of GNOME Shell 50 on Wayland: Yaru, the Ubuntu wallpaper, the dock and desktop icons, with GNOME Terminal, Files and Chromium. At idle it uses about 950 MiB of memory (measured on arm64), as GNOME Shell draws in software. Its WebRTC stream, ports and `?webrtc=0` work as in `labwc`.

```shell
docker run -p 6080:80 -p 8443:8443/udp ghcr.io/fcwu/docker-ubuntu-vnc-desktop:<version>-ubuntu-26.04-gnome
```

<img src="screenshots/ubuntu-26.04-gnome.jpg" width=700/>

- GNOME has no VNC server, so `vncd` serves VNC itself on port 5900. With `VNC_PASSWORD` set it uses plain VNC authentication: only the first 8 characters of the password count, and there is no user name.
- `/api/type` types characters the keyboard layout has and commits the others, such as Chinese, through GNOME Shell's input method. `/api/windows` gives the window position and size.
- Files (Nautilus 50) does not run as root: set `USER` to use it.
- Background services the container does not need are left out: file indexing (Tracker), online accounts, location, disks and volume monitors. Files still browses the file system.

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

**Cloudflare Tunnel** (`cloudflared`) needs no certificate or open port: point a public hostname at the container's HTTP service, for example `http://desktop:80`. WebSockets pass through without extra settings. Protect the hostname with Cloudflare Access or `HTTP_PASSWORD`, since the desktop is otherwise open to anyone with the URL.

### Serving under a sub-path

To serve the desktop under a sub-path such as `https://example.com/desk/`, set `RELATIVE_URL_ROOT` to the path without leading or trailing slashes, and have the proxy forward `/desk/` unchanged, without stripping the prefix:

```shell
docker run -p 6080:80 -e RELATIVE_URL_ROOT=desk ghcr.io/fcwu/docker-ubuntu-vnc-desktop
```

The desktop is then at `http://127.0.0.1:6080/desk/` as well as at the root.

## Screen Resolution

The desktop takes the size of the browser window when the page opens, and follows the window when it changes size: half a second after you stop resizing, the desktop changes to the new size. Open windows stay, the panel or dock moves to the new edge, and the client keeps its connection. If the live resize fails, the desktop restarts at the new size instead, which closes open windows.

To keep the desktop size when the window changes, turn off **Resize desktop with window** in the noVNC Settings panel (the gear in the control bar on the left). The browser remembers the choice. With it off, the **Fit desktop to window** button in the control bar (below the full screen button) resizes the desktop once; opening `http://127.0.0.1:6080/resize` or calling `/api/reset?w=WIDTH&h=HEIGHT` resizes the same way.

When several browsers show the same container with the setting on, the last window to change size sets the desktop size for all of them. Turn the setting off in the browsers that should only watch.

You may choose a fixed resolution by passing `RESOLUTION` environment variable; the setting and the button are then disabled. For example

```shell
docker run -p 6080:80 -e RESOLUTION=1920x1080 -v /dev/shm:/dev/shm ghcr.io/fcwu/docker-ubuntu-vnc-desktop
```

## Copy files into the desktop

Drag files from Finder, Explorer or another file manager onto the desktop in the browser. They are copied into the home directory of the desktop user (`/root`, or `/home/$USER` when `USER` is set) and owned by that user. A file whose name is taken is stored as `name (1).ext`, `name (2).ext` and so on; existing files are never overwritten. The noVNC status bar shows the progress and the stored names. Folders are skipped.

Scripts can upload the same way:

```shell
curl -H 'Content-Type: application/octet-stream' --data-binary @report.pdf \
  'http://127.0.0.1:6080/api/upload?name=report.pdf'
```

## Typing Chinese, Japanese and Korean

Type with your own computer's input method: switch to Cangjie, Zhuyin, Pinyin or any other input source and type in the VNC view as usual. The composition and the candidate window appear next to the mouse pointer, and the chosen text is typed into the focused desktop window. The desktop needs no input method of its own. This works in the bundled web client on computers with a keyboard; other VNC clients send keys as before.

## Sound (Preview version and Linux only)

It only works in Linux. 

First of all, insert kernel module `snd-aloop` and specify `2` as the index of sound loop device

```shell
sudo modprobe snd-aloop index=2
```

Start the container

```shell
docker run -it --rm -p 6080:80 --device /dev/snd -e ALSADEV=hw:2,0 ghcr.io/fcwu/docker-ubuntu-vnc-desktop:5.0.0-ubuntu-24.04-xfce4-video
```

where `--device /dev/snd -e ALSADEV=hw:2,0` means to grant sound device to container and set basic ASLA config to use card 2.

Video mode needs ffmpeg, which the default image leaves out. Use a `-video` tag as above, or build with `--build-arg VIDEO=true` (see [DEVELOPMENT.md](DEVELOPMENT.md#build-and-run)).

Launch a browser with URL http://127.0.0.1:6080/?video, where `video` means to start with video mode (the screen is streamed as H.264 with sound; keyboard and mouse still go through VNC). Click the page once so the browser allows audio. Now you can start Chromium from the applications menu (Internet -> Web Browser (Sound)) and try to play some video. On an image without ffmpeg, `?video` shows the normal VNC view.

Following is the screen capture of these operations. Turn on your sound at the end of video!

[![demo video](http://img.youtube.com/vi/Kv9FGClP1-k/0.jpg)](http://www.youtube.com/watch?v=Kv9FGClP1-k)


## Extra programs

Programs in `[program:<name>]` sections of `/etc/supervisor/conf.d/*.conf` are started after the desktop and restarted when they exit. Supported keys: `command`, `user`, `directory`, `environment`, `priority`, `autostart`. `DISPLAY=:1` is set for them; on Wayland they get `WAYLAND_DISPLAY` and Xwayland's `DISPLAY=:0` instead, and in GNOME on Wayland also `XAUTHORITY`.

```ini
[program:clock]
command=/usr/bin/xclock
user=doro
```

```shell
docker run -p 6080:80 -e USER=doro -v ${PWD}/clock.conf:/etc/supervisor/conf.d/clock.conf ghcr.io/fcwu/docker-ubuntu-vnc-desktop
```

To run a command once when the desktop starts, put a `.desktop` file in `~/.config/autostart` of the desktop user.

## Agent API and MCP

With `AGENT_API=true` the container is a desktop for AI agents: they can take screenshots, click, type and list windows over HTTP or [MCP](https://modelcontextprotocol.io), with no VNC client and no `xdotool` in the image.

```shell
docker run -p 6080:80 -e AGENT_API=true -e HTTP_PASSWORD=secret \
  -v /dev/shm:/dev/shm ghcr.io/fcwu/docker-ubuntu-vnc-desktop
```

Add it to Claude Code as an MCP server (user `root` unless `USER` is set):

```shell
claude mcp add --transport http desktop http://localhost:6080/api/mcp \
  --header "Authorization: Basic $(printf root:secret | base64)"
```

Then ask Claude in plain words. Some things to try:

- "Take a screenshot of the desktop and tell me what is open."
- "Open a terminal, run `uname -a` and `df -h /`, and tell me the output."
- "Open Chromium, go to https://example.com, scroll to the bottom and tell me the link text."
- "Drag the Chromium window to the bottom right of the screen."
- "Open http://host.docker.internal:3000 in Chromium, sign up with a test account and tell me if any page looks broken." (`host.docker.internal` is the Docker host; on Linux add `--add-host host.docker.internal:host-gateway` to `docker run`.)

The MCP tools are `screenshot`, `click`, `move`, `drag`, `scroll`, `key`, `type` and `list_windows`. The same operations as plain HTTP:

```shell
curl -u root:secret -o screen.png 'http://localhost:6080/api/screenshot?max_width=1280'
curl -u root:secret -H 'Content-Type: application/json' http://localhost:6080/api/input -d '{"actions": [
  {"type": "click", "x": 640, "y": 400},
  {"type": "type", "text": "中文 hello"},
  {"type": "key", "keys": "ctrl+s"}
]}'
curl -u root:secret http://localhost:6080/api/windows
```

- Coordinates are screen pixels. A scaled screenshot reports the real size in `X-Screen-Width`/`X-Screen-Height` (HTTP) or in its text (MCP).
- Actions: `move`, `click` (`button`, `count`), `down`/`up`, `drag` (`from`, `to`), `scroll` (`dx`, `dy` in wheel clicks), `key` (xdotool names such as `Return`, `ctrl+shift+t`, `super`), `type` (any UTF-8 text) and `wait` (`ms`). A request is checked as a whole before anything runs.
- The agent API controls the desktop like a VNC viewer does. Set `HTTP_PASSWORD` whenever the port is reachable from other machines or from a browser you use for other sites. Requests from other web sites are refused.

## Troubleshooting and FAQ

1. boot2docker connection issue, https://github.com/fcwu/docker-ubuntu-vnc-desktop/issues/2
2. Multi-language supports, https://github.com/fcwu/docker-ubuntu-vnc-desktop/issues/80
3. Autostart, https://github.com/fcwu/docker-ubuntu-vnc-desktop/issues/85#issuecomment-466778407
4. Extra VNC server arguments: `XVNC_ARGS` (x11vnc and `X11VNC_ARGS` are gone since live resizing, https://github.com/fcwu/docker-ubuntu-vnc-desktop/issues/215)
5. firefox/chrome crash (/dev/shm), https://github.com/fcwu/docker-ubuntu-vnc-desktop/issues/112
6. resize display size without closing windows: open `/resize` or call `/api/reset?w=1280&h=720`

## License

See the LICENSE file for details.
