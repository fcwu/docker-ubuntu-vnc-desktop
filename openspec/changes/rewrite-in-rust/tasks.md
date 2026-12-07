## 1. Remove the old stack

- [x] 1.1 Delete the Python backend, nginx and supervisord configs, `startup.sh`, `xvfb.sh`, the Vue `web/` app, both submodules, `Dockerfile.j2`, per-arch Dockerfiles, `flavors/` and `hooks/`; verify `git ls-files` lists none of them

## 2. vncd core

- [x] 2.1 Configuration from environment variables (users, ports, resolution, URL root, flavor, secrets) with unit tests for defaults, custom values and rejected input; verify `cargo test config` passes
- [x] 2.2 Process spawning with reaper registry, subreaper and privilege drop; verify `procs` tests (exit code, process-group stop) and, in a container, that a `setsid` orphan is re-parented to PID 1 and leaves no zombie
- [x] 2.3 Program definitions per flavor (Xvfb, desktop session, x11vnc with `VNC_PASSWORD`/`X11VNC_ARGS`/`OPENBOX_ARGS`) as pure functions; verify unit tests for each flavor
- [x] 2.4 `/etc/supervisor/conf.d/*.conf` `[program:x]` parser; verify unit tests for command splitting, `environment` quoting, priority and unknown keys
- [x] 2.5 Supervisor with ordered start, X socket readiness, restart backoff, group restart and graceful stop; verify an integration test restarts a killed program and stops a process group
- [x] 2.6 Startup setup: user creation, password, default settings copy, wallpaper config, LXQt session seed, VNC password file, runtime dir, `/dev/snd` group; verify in the container with `USER=doro` (task 6.3)
- [x] 2.7 `healthcheck` subcommand; verify it exits 0 against a healthy container and 1 when port 6079 is closed

## 3. Web gateway

- [x] 3.1 Router with static files, URL-root and `/websockify` rewriting, basic auth; verify in-process tests for prefix stripping, 401/200 and the auth-free internal listener
- [x] 3.2 State, health, reset and resize endpoints with long polling; verify tests for immediate vs. waiting `/api/state` and the reset size validation
- [x] 3.3 WebSocket-to-TCP bridge with `binary` subprotocol; verify noVNC completes the RFB handshake through `/websockify` and `/approot/websockify`, and `wss://` upgrade returns 101
- [x] 3.4 FLV endpoint that spawns ffmpeg and kills it on disconnect; verify unit test of ffmpeg arguments with and without audio
- [x] 3.5 HTTP, HTTPS, 6081 and 127.0.0.1:6079 listeners plus SIGTERM shutdown in `main`; verify `cargo build --release` for musl succeeds
- [x] 3.6 Stop ffmpeg when the client stops reading without closing the socket; verify no ffmpeg remains 15 s after Chrome leaves `?video`
- [x] 3.7 Look up ffmpeg on `PATH`; without it answer 503 on `/api/live.flv`, report `videoAvailable: false` and keep the framebuffer on; verify unit tests with and without a fake ffmpeg

## 4. Frontend

- [x] 4.1 `index.html` + `app.js` porting the Vue polling, resize, reconnect and video logic; verify in the browser (task 6.4)
- [x] 4.2 `vncd-hook.js` injected into upstream noVNC `vnc.html` to post connection state; verify the page reconnects after x11vnc is killed
- [x] 4.3 Keep `video.html` with flv.js; verify `?video` loads the stream
- [x] 4.4 Fall back to the VNC view when `videoAvailable` is false; verify `?video` on the default image shows the desktop in Chrome

## 5. Image build

- [x] 5.1 `docker/install-packages.sh` for Ubuntu/Debian × lxde/lxqt/xfce4 with browser selection per distribution and architecture; verify builds in task 6.1
- [x] 5.2 Multi-stage `Dockerfile` (vncd musl builder, noVNC fetch + hook injection, runtime) with `BASE_IMAGE`/`FLAVOR` args and `HEALTHCHECK`; verify `docker build` succeeds for the default arguments
- [x] 5.3 Rewrite the Makefile (`build`, `run`, `shell`, `gen-ssl`, `test`, `buildx` matrix); verify `make build` and `make test`
- [x] 5.4 GitHub Actions workflow running `cargo test` and a build matrix of bases and flavors; verify the YAML parses with `docker run --rm -v $PWD:/w rhysd/actionlint`
- [x] 5.5 Chromium as the only browser (xtradeb PPA with fingerprint check and APT pin on Ubuntu) and the `VIDEO` build argument for ffmpeg; verify Chromium starts from the menu on Ubuntu and Debian, and `which ffmpeg` with and without `VIDEO=true`
- [ ] 5.6 Build matrix on native amd64/arm64 runners with smoke tests of default and `-video` images, and a publish job that merges per-arch tags on GHCR; verify the first `develop` run is green and `docker buildx imagetools inspect` shows both architectures for `latest`

## 6. Verification

- [ ] 6.1 Build `ubuntu:24.04`, `ubuntu:26.04`, `debian:12`, `debian:13` with lxde on arm64, plus `ubuntu:24.04` amd64 and the lxqt and xfce4 flavors; verify every build succeeds and the container turns `healthy` (all 24 combinations in the CI run of task 5.6)
- [x] 6.2 Check `VNC_PASSWORD`, `HTTP_PASSWORD`, `RESOLUTION`, `RELATIVE_URL_ROOT`, `SSL_PORT`, `OPENBOX_ARGS`, `X11VNC_ARGS` with curl and `ps` inside the container; verify each matches its spec scenario
- [x] 6.3 Check `USER=doro PASSWORD=pw`, container restart, secret variables absent from desktop process environments, and `docker stop` exit code 0
- [x] 6.4 Open the web client in Chrome (Claude in Chrome) for each base and flavor, plus `?video`, `/resize`, the URL prefix and HTTPS; save screenshots under `screenshots/`

## 7. Documentation

- [x] 7.1 Rewrite README (tags/bases, flavors, all environment variables, build instructions), ARCHITECTURE.md and DEVELOPMENT.md; verify every environment variable in `config.rs` is documented
