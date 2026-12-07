# docker-ubuntu-vnc-desktop

[![ci](https://github.com/fcwu/docker-ubuntu-vnc-desktop/actions/workflows/ci.yml/badge.svg?branch=develop)](https://github.com/fcwu/docker-ubuntu-vnc-desktop/actions/workflows/ci.yml)

docker-ubuntu-vnc-desktop is a Docker image to provide web VNC interface to access an Ubuntu or Debian desktop: Xfce, or GNOME with the Ubuntu look.

The container runs a single Rust program, `vncd`, as its entrypoint. It starts Xvfb, the desktop and x11vnc, keeps them running, and serves the browser client, the VNC WebSocket bridge and a small HTTP API. See [ARCHITECTURE.md](ARCHITECTURE.md).

<!-- @import "[TOC]" {cmd="toc" depthFrom=2 depthTo=2 orderedList=false} -->

<!-- code_chunk_output -->

- [Quick Start](#quick-start)
- [VNC Viewer](#vnc-viewer)
- [HTTP Base Authentication](#http-base-authentication)
- [SSL](#ssl)
- [Screen Resolution](#screen-resolution)
- [Default Desktop User](#default-desktop-user)
- [Deploy to a subdirectory (relative url root)](#deploy-to-a-subdirectory-relative-url-root)
- [Sound (Preview version and Linux only)](#sound-preview-version-and-linux-only)
- [Extra programs](#extra-programs)
- [Environment variables](#environment-variables)
- [Build the image](#build-the-image)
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

Images are published to `ghcr.io/fcwu/docker-ubuntu-vnc-desktop` for `linux/amd64` and `linux/arm64`. The tag is `<base>-<flavor>`, and `latest` is `ubuntu-24.04-xfce4`:

| Base | Tags |
|------|------|
| Ubuntu 24.04 | `ubuntu-24.04-xfce4`, `ubuntu-24.04-gnome` |
| Ubuntu 26.04 | `ubuntu-26.04-xfce4` |
| Debian 13 | `debian-13-xfce4`, `debian-13-gnome` |

The `gnome` flavor is GNOME Shell; on Ubuntu it has the look of a fresh Ubuntu Desktop install (Yaru, Ubuntu wallpaper and dock). Compressed, it is about 200 MB larger than `xfce4`, and at idle it uses about 460 MiB of memory against 130 MiB for `xfce4` (measured on arm64). Ubuntu 26.04 has no `gnome` tag because GNOME 50 no longer has an X11 session. Power management and screen lock are not available, as the container has no systemd or logind.

<img src="screenshots/ubuntu-24.04-gnome.jpg" width=700/>

Every tag has a `-video` variant, e.g. `ubuntu-24.04-xfce4-video`, that adds ffmpeg for [video mode](#sound-preview-version-and-linux-only). The tags ending in `-amd64` or `-arm64` are single-architecture build outputs.

These tags follow `develop`. Each release also publishes fixed tags with the version in front, e.g. `3.0.0-ubuntu-24.04-gnome` and `3.0.0-debian-13-xfce4-video`; `3.0.0` is `3.0.0-ubuntu-24.04-xfce4`. Pin one of them to stay on a release.

Browser: Chromium on every image. Ubuntu's own `chromium` package installs a snap, which does not run in a container, so Ubuntu images take the deb build from the [xtradeb PPA](https://launchpad.net/~xtradeb/+archive/ubuntu/apps).

Images for Ubuntu 14.04 to 20.04 and armhf are no longer built. The old tags on Docker Hub `dorowu/ubuntu-desktop-lxde-vnc` (`focal`, `bionic`, `xenial`, `trusty`) stay available; their sources are on the `master` branch.

LXDE, LXQt and Debian 12 images are no longer built. Their last `lxde`, `lxqt` and `debian-12-*` tags on GHCR stay available but get no updates; switch to `xfce4` or `gnome`. `OPENBOX_ARGS` was removed with LXDE: use `~/.config/autostart` or an [extra program](#extra-programs) instead.

## VNC Viewer

Forward VNC service port 5900 to host by

```shell
docker run -p 6080:80 -p 5900:5900 -v /dev/shm:/dev/shm ghcr.io/fcwu/docker-ubuntu-vnc-desktop
```

Now, open the vnc viewer and connect to port 5900. If you would like to protect vnc service by password, set environment variable `VNC_PASSWORD`, for example

```shell
docker run -p 6080:80 -p 5900:5900 -e VNC_PASSWORD=mypassword -v /dev/shm:/dev/shm ghcr.io/fcwu/docker-ubuntu-vnc-desktop
```

A prompt will ask password either in the browser or vnc viewer.

## HTTP Base Authentication

This image provides base access authentication of HTTP via `HTTP_PASSWORD`

```shell
docker run -p 6080:80 -e HTTP_PASSWORD=mypassword -v /dev/shm:/dev/shm ghcr.io/fcwu/docker-ubuntu-vnc-desktop
```

## SSL

To connect with SSL, generate self signed SSL certificate first if you don't have it

```shell
mkdir -p ssl
openssl req -x509 -nodes -days 365 -newkey rsa:2048 -keyout ssl/nginx.key -out ssl/nginx.crt
```

Specify SSL port by `SSL_PORT` and mount the certificate and key at `/etc/nginx/ssl/nginx.crt` and `/etc/nginx/ssl/nginx.key` (or point `SSL_CERT` and `SSL_KEY` elsewhere). Plain HTTP on port 80 stays available.

```shell
docker run -p 6081:443 -e SSL_PORT=443 -v ${PWD}/ssl:/etc/nginx/ssl -v /dev/shm:/dev/shm ghcr.io/fcwu/docker-ubuntu-vnc-desktop
```

## Screen Resolution

The Resolution of virtual desktop adapts browser window size when first connecting the server.

After resizing the browser window, click the **Fit desktop to window** button in the noVNC control bar on the left (below the full screen button). A dialog shows the current and the new size; choose **Resize** to apply it or **Cancel** to keep the current size. The client reconnects by itself, without reloading the page.

Resizing restarts the desktop (Xvfb, the desktop session and x11vnc), so every open window closes and unsaved work is lost. Programs without a window keep running, and [extra programs](#extra-programs) start again on their own. The same restart happens when you open `http://127.0.0.1:6080/resize` or call `/api/reset?w=WIDTH&h=HEIGHT` directly.

You may choose a fixed resolution by passing `RESOLUTION` environment variable; the button is then disabled. For example

```shell
docker run -p 6080:80 -e RESOLUTION=1920x1080 -v /dev/shm:/dev/shm ghcr.io/fcwu/docker-ubuntu-vnc-desktop
```

## Clipboard

The web client syncs the clipboard with the desktop, including Chinese and other non-Latin text:

- Copy in the desktop (Ctrl+C or the context menu) and the text lands in your browser's clipboard.
- Copy something on your computer, click into the desktop, and paste there with Ctrl+V (Ctrl+Shift+V in terminals). On macOS use Ctrl+V, not Cmd+V, inside the desktop.

Automatic sync needs the browser's async Clipboard API, which is only available on HTTPS (see [SSL](#ssl)) or `http://localhost`. The first time, Chrome asks whether the page may see the clipboard; allow it. Without it, open the clipboard panel in the noVNC side bar: it shows the desktop clipboard, and text you type or paste there is copied to the desktop.

VNC viewers connected to port 5900 use x11vnc's own clipboard, which the VNC protocol limits to Latin-1 text.

## Default Desktop User

The default user is `root`. You may change the user and password respectively by `USER` and `PASSWORD` environment variable. The user is created on first start with `sudo` rights, and the window manager and desktop run as this user. For example,

```shell
docker run -p 6080:80 -e USER=doro -e PASSWORD=password -v /dev/shm:/dev/shm ghcr.io/fcwu/docker-ubuntu-vnc-desktop
```

## Deploy to a subdirectory (relative url root)

You may deploy this application to a subdirectory, for example `/some-prefix/`. You then can access application by `http://127.0.0.1:6080/some-prefix/`. This can be specified using the `RELATIVE_URL_ROOT` configuration option like this

```shell
docker run -p 6080:80 -e RELATIVE_URL_ROOT=some-prefix ghcr.io/fcwu/docker-ubuntu-vnc-desktop
```

NOTE: this variable should not have any leading and trailing splash (/)

## Sound (Preview version and Linux only)

It only works in Linux. 

First of all, insert kernel module `snd-aloop` and specify `2` as the index of sound loop device

```shell
sudo modprobe snd-aloop index=2
```

Start the container

```shell
docker run -it --rm -p 6080:80 --device /dev/snd -e ALSADEV=hw:2,0 ghcr.io/fcwu/docker-ubuntu-vnc-desktop:ubuntu-24.04-xfce4-video
```

where `--device /dev/snd -e ALSADEV=hw:2,0` means to grant sound device to container and set basic ASLA config to use card 2.

Video mode needs ffmpeg, which the default image leaves out. Use a `-video` tag as above, or build with `--build-arg VIDEO=true` (see [Build the image](#build-the-image)).

Launch a browser with URL http://127.0.0.1:6080/?video, where `video` means to start with video mode (the screen is streamed as H.264 with sound; keyboard and mouse still go through VNC). Click the page once so the browser allows audio. Now you can start Chromium from the applications menu (Internet -> Web Browser (Sound)) and try to play some video. On an image without ffmpeg, `?video` shows the normal VNC view.

Following is the screen capture of these operations. Turn on your sound at the end of video!

[![demo video](http://img.youtube.com/vi/Kv9FGClP1-k/0.jpg)](http://www.youtube.com/watch?v=Kv9FGClP1-k)


## Extra programs

Programs in `[program:<name>]` sections of `/etc/supervisor/conf.d/*.conf` are started after the desktop and restarted when they exit. Supported keys: `command`, `user`, `directory`, `environment`, `priority`, `autostart`. `DISPLAY=:1` is set for them.

```ini
[program:clock]
command=/usr/bin/xclock
user=doro
```

```shell
docker run -p 6080:80 -e USER=doro -v ${PWD}/clock.conf:/etc/supervisor/conf.d/clock.conf ghcr.io/fcwu/docker-ubuntu-vnc-desktop
```

To run a command once when the desktop starts, put a `.desktop` file in `~/.config/autostart` of the desktop user.

## Environment variables

| Variable | Default | Meaning |
|----------|---------|---------|
| `USER` | `root` | Desktop user, created on first start |
| `PASSWORD` | `ubuntu` | Password of `USER` (not used for root) |
| `VNC_PASSWORD` | | Password for VNC clients and the web client |
| `HTTP_PASSWORD` | | Enables HTTP basic authentication with user `USER` |
| `RESOLUTION` | adapts to the browser | Fixed screen size such as `1920x1080` |
| `HTTP_PORT` | `80` | Port of the web client inside the container |
| `SSL_PORT` | | Enables HTTPS on this port |
| `SSL_CERT`, `SSL_KEY` | `/etc/nginx/ssl/nginx.crt`, `.key` | Certificate and key for HTTPS |
| `RELATIVE_URL_ROOT` | | Serve under `/<prefix>/` as well |
| `LANG` | `C.UTF-8` | Locale of the desktop; set another UTF-8 locale if the image has it |
| `X11VNC_ARGS` | | Extra x11vnc arguments |
| `ALSADEV` | | ALSA device for sound, e.g. `hw:2,0` |
| `VNCD_LOG` | `info` | Log filter of `vncd`, e.g. `debug` |

`PASSWORD`, `VNC_PASSWORD` and `HTTP_PASSWORD` are removed from the environment of every process in the desktop.

## Build the image

| Build argument | Default | Values |
|---|---|---|
| `BASE_IMAGE` | `ubuntu:24.04` | `ubuntu:24.04`, `ubuntu:26.04`, `debian:13` |
| `FLAVOR` | `xfce4` | `xfce4`, `gnome` (not on `ubuntu:26.04`) |
| `VIDEO` | `false` | `true` installs ffmpeg for video mode |

```shell
make build BASE_IMAGE=debian:13 FLAVOR=xfce4 VIDEO=true
make run
```

or with Docker directly:

```shell
docker build --build-arg BASE_IMAGE=debian:13 --build-arg FLAVOR=gnome -t desktop .
docker buildx build --platform linux/amd64,linux/arm64 -t <repo>:<tag> --push .
```

`make test` runs the `vncd` tests in a Rust container. See [DEVELOPMENT.md](DEVELOPMENT.md).

## Troubleshooting and FAQ

1. boot2docker connection issue, https://github.com/fcwu/docker-ubuntu-vnc-desktop/issues/2
2. Multi-language supports, https://github.com/fcwu/docker-ubuntu-vnc-desktop/issues/80
3. Autostart, https://github.com/fcwu/docker-ubuntu-vnc-desktop/issues/85#issuecomment-466778407
4. x11vnc arguments(multiptr), https://github.com/fcwu/docker-ubuntu-vnc-desktop/issues/101
5. firefox/chrome crash (/dev/shm), https://github.com/fcwu/docker-ubuntu-vnc-desktop/issues/112
6. resize display size without destroying container: open `/resize` or call `/api/reset?w=1280&h=720`

## License

See the LICENSE file for details.
