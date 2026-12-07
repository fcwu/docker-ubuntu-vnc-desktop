## Why

The image is assembled from five runtimes that each need their own upkeep: a Python 2/3 Flask backend pinned to 2019 packages, nginx configured with `sed`, Python websockify, supervisord with tini, and a Vue 2 / webpack 3 frontend that no longer builds on current Node. The last supported base is Ubuntu 20.04, which is past standard support, and the Jinja Dockerfile template only handles LXDE on Ubuntu 20.04. Replacing the glue with one Rust binary removes the Python and Node toolchains from the image and lets the same build run on the current Ubuntu and Debian releases.

## What Changes

- Add `vncd`, a single static Rust binary that is the container entrypoint. It is PID 1 (reaps zombies), applies the environment-variable configuration, supervises Xvfb, the desktop session and x11vnc, and serves the web client, the JSON API, the WebSocket-to-VNC bridge and the FLV video stream.
- Remove nginx, supervisord, tini, Python websockify and the Flask backend. `/startup.sh` stays as a shim that execs `vncd`.
- Replace the Vue/webpack frontend with static HTML and JavaScript that keeps the same behavior (auto-resize to the browser window, reconnect, video mode). noVNC is taken from an upstream release at build time instead of a git submodule.
- Replace `Dockerfile.j2`, the per-arch Dockerfiles and the jinja2cli Makefile step with one multi-stage `Dockerfile` driven by `--build-arg BASE_IMAGE=... FLAVOR=...`, built natively per platform with buildx.
- Support `ubuntu:24.04`, `ubuntu:26.04`, `debian:12` and `debian:13` on `linux/amd64` and `linux/arm64`, with the `lxde`, `lxqt` and `xfce4` flavors.
- GitHub Actions builds and smoke-tests every base, flavor and architecture, and on `develop` publishes multi-arch images to `ghcr.io/fcwu/docker-ubuntu-vnc-desktop` with tags `<base>-<flavor>`, `<base>-<flavor>-video` and `latest`.
- Keep every documented environment variable: `VNC_PASSWORD`, `X11VNC_ARGS`, `OPENBOX_ARGS`, `RESOLUTION`, `USER`, `PASSWORD`, `SSL_PORT`, `HTTP_PASSWORD`, `RELATIVE_URL_ROOT`, `ALSADEV`. Add `HTTP_PORT`, `SSL_CERT` and `SSL_KEY`.
- Keep extra programs dropped into `/etc/supervisor/conf.d/*.conf`: `vncd` reads their `[program:x]` sections.
- **BREAKING**: Ubuntu 14.04–20.04 bases and the `armhf` architecture are no longer built. Images on those tags stay on Docker Hub unchanged.
- **BREAKING**: The window manager and desktop processes run as `USER` instead of root, so `OPENBOX_ARGS --startup` commands run as the desktop user.
- **BREAKING**: Chromium is the only browser; Firefox and Google Chrome are no longer installed. On Ubuntu, Chromium comes from the xtradeb PPA because the Ubuntu package is a snap wrapper.
- **BREAKING**: The default image does not contain ffmpeg, so `?video` shows the plain VNC view. Building with `--build-arg VIDEO=true` restores video mode.

## Capabilities

### New Capabilities

- `desktop-runtime`: container startup, desktop user setup, the supervised X/VNC/desktop process set, configuration through environment variables, extra supervised programs and shutdown.
- `web-gateway`: the HTTP/HTTPS front door: static web client, VNC over WebSocket, the state/health/reset/resize API, FLV video with sound, basic authentication and the URL prefix.
- `image-build`: which base images, flavors and architectures the Dockerfile builds and what software each image contains.

### Modified Capabilities

None. The repository has no existing OpenSpec specs.

## Impact

- Code: `rootfs/usr/local/lib/web/backend` (Python), `web/` (Vue), `rootfs/etc/nginx`, `rootfs/etc/supervisor`, `rootfs/startup.sh`, `Dockerfile.*`, `flavors/`, `hooks/` and both git submodules are removed; `vncd/` (Rust crate), `frontend/` and `docker/` are added.
- Image contents: no Python, Node, nginx or supervisord in the runtime image. Internal ports: 80 (HTTP), `SSL_PORT` (HTTPS), 6079 (loopback API for the health check), 6081 (web client without the URL prefix), 5900 (VNC).
- Users who mount a custom `/etc/supervisor/supervisord.conf` or nginx config lose that hook; `/etc/supervisor/conf.d/*.conf` program sections and the SSL key paths `/etc/nginx/ssl/nginx.{crt,key}` keep working.
- Docs: README, ARCHITECTURE.md, DEVELOPMENT.md and the Makefile are rewritten.
