## Context

Today `startup.sh` edits `supervisord.conf`, `xvfb.sh` and the nginx site with `sed`, then execs `tini -- supervisord`. nginx serves the Vue build and proxies `/api` to Flask on 6079 and `/websockify` to Python websockify on 6081. Flask answers the state API by shelling out to `supervisorctl status` and `x11vnc -query`, and resizes by rewriting `xvfb.sh` and running `supervisorctl restart x:`. The specs in this change describe the behavior to keep; this document covers how one binary provides it.

## Goals / Non-Goals

**Goals:**
- One statically linked binary that runs unchanged on every supported base image and architecture.
- Behavior compatible with the existing environment variables and URLs, so current `docker run` lines keep working.
- Each piece testable without X: configuration parsing, program definitions, conf.d parsing, ffmpeg arguments and HTTP routing are pure functions or in-process tests.

**Non-Goals:**
- Changing the VNC stack (Xvfb + x11vnc) or replacing noVNC.
- Dynamic resize without restarting the desktop session (xrandr on Xvfb). The current restart-on-resize behavior is kept.
- Full supervisord compatibility: only `[program:x]` sections with the keys named in the spec.
- Rebuilding armhf or Ubuntu releases older than 24.04.

## Decisions

### One binary, built for musl
`vncd` is built with `rust:alpine` for the target platform, giving a static executable with no glibc version coupling to the base image. A per-base glibc build would need one builder per distribution; musl removes that. rustls with the `ring` provider avoids OpenSSL and the cmake that `aws-lc-rs` needs.

### Own process supervision instead of tini + supervisord
`vncd` sets itself as child subreaper and runs a reaper task on SIGCHLD that calls `waitpid(-1, WNOHANG)` in a loop. Because a blanket `waitpid(-1)` would steal exit statuses from `tokio::process`, every child (supervised programs, ffmpeg, one-shot `x11vnc -remote` calls) is spawned through one helper that registers the pid in a table under the same lock used by the reaper, and receives its exit status through a oneshot channel. Unknown pids are orphans and are only reaped.

Each supervised program runs in its own task: spawn → wait for exit or a control message → restart with backoff (1 s doubling to 10 s, reset after 10 s of uptime). Children start in their own session (`setsid`) so stop signals go to the whole process group; user programs drop privileges with `initgroups`/`setgid`/`setuid` in `pre_exec`. Programs start in priority order; the X programs wait for `/tmp/.X11-unix/X1` before the desktop starts, which replaces supervisord's start-and-retry behavior with a direct dependency.

Alternative considered: keep tini and supervisord and only replace Flask. Rejected because the resize path then still depends on rewriting files and calling `supervisorctl`, and the image still needs Python for supervisord.

### axum gateway replaces nginx, websockify and Flask
One axum router serves static files (`tower-http` `ServeDir`), the API, the FLV stream and the WebSocket bridge. A request-rewrite layer in front of the router strips `RELATIVE_URL_ROOT` and maps any path ending in `/websockify` to `/websockify`, which reproduces nginx's `location ~ .*/(api/.*|websockify)`. The same router is bound to several listeners: public HTTP and HTTPS (with basic auth when `HTTP_PASSWORD` is set), 6081 (same content and auth), and 127.0.0.1:6079 without auth for the health check. TLS uses `axum-server` with rustls; certificate paths default to the old nginx paths.

### State and long polling
State lives in memory: current resolution, `sizeChangedCount`, last health and an event id in a `tokio::sync::watch` channel. A monitor task recomputes health every second and bumps the id on change; resize and restart bump it too. `/api/state` subscribes before comparing ids, so a change between check and wait is not lost. Width and height come from the resolution `vncd` passed to Xvfb, removing the `x11vnc -query` call. The `video` flag is only sent to x11vnc (`-remote nofb|fb`) when it differs from the last value sent since x11vnc started, instead of on every poll.

### Frontend without a build step
The Vue app is one component with polling logic; it becomes `index.html` + `app.js` with the same algorithm (poll `/api/state`, call `/api/reset` with the iframe size when not fixed and `sizeChangedCount == 0`, load noVNC in an iframe, switch to `video.html` for `?video`). noVNC's own `vnc.html` from an upstream release is used in place; a small module script injected at build time posts `connected`/`disconnected` to the parent, as the old patched copy did. This keeps the noVNC control bar (clipboard, keys, settings) and removes Node from the build.

### Package installation script
`docker/install-packages.sh` reads `/etc/os-release` and installs per distribution. Every image gets Chromium as its only browser: Debian from its archive, Ubuntu from the xtradeb PPA (the archive package is a snap wrapper that cannot run in a container). The PPA key is fetched by fingerprint and checked, and an APT pin lets only `chromium*` packages come from the PPA. Ubuntu also gets `fonts-ubuntu`. Package names that differ between releases (theme engines) go through an `install only if available` helper so one script covers all four bases.

### Optional ffmpeg
ffmpeg and its codec libraries are the largest optional part of the image and only serve `?video`. The build argument `VIDEO` (default `false`) decides whether `install-packages.sh` installs it. `vncd` looks up `ffmpeg` on `PATH` at startup: without it `/api/live.flv` answers 503, `/api/state` reports `videoAvailable: false`, x11vnc keeps sending the framebuffer, and the web client falls back to the VNC view.

## Risks / Trade-offs

- [PID 1 bugs take the whole container down] → keep the main loop small, cover the reaper and supervisor with integration tests that spawn real processes, and exit non-zero only on startup errors.
- [LXQt session asks for a window manager on first start] → pre-seed `~/.config/lxqt/session.conf` with `window_manager=openbox` when it does not exist.
- [Running openbox as `USER` instead of root changes which openbox config is read] → documented as breaking in the proposal; the default config is the same for both.
- [ffmpeg option drift across releases (ffmpeg 5.1 to 8.0)] → use only long-standing options (`-tune zerolatency`, `libx264`, `libmp3lame`, `dump_extra`) and check the stream on Debian 12 and Ubuntu 26.04.
- [The xtradeb PPA is a third-party repository] → the key is pinned by fingerprint, the APT pin limits it to `chromium*`, and a PPA outage stops the build instead of producing an image without a browser.

## Migration Plan

New images are published to `ghcr.io/fcwu/docker-ubuntu-vnc-desktop`; users switch the image name in their `docker run` lines and keep the options. Users who mounted a custom `supervisord.conf` move their `[program:x]` sections into `/etc/supervisor/conf.d/`. Users who mounted nginx configs for TLS keep the certificate mount; other nginx customizations need a reverse proxy in front. The old Dockerfiles stay available on the `master` branch and in git history for older bases.

### Publishing
CI builds each base, flavor and architecture on a native runner (`ubuntu-latest`, `ubuntu-24.04-arm`) with plain `docker build`, so the `VIDEO=true` variant reuses the desktop layer and both images are smoke-tested before anything is pushed. On `develop` each job pushes `<tag>-amd64` / `<tag>-arm64`, and a publish job joins them with `docker buildx imagetools create` into `<tag>` and `<tag>-video`, plus `latest` for `ubuntu-24.04-lxde`. GHCR is used because the workflow's `GITHUB_TOKEN` can push to it without extra secrets; Docker Hub keeps only the old tags.
