# image-build Specification

## Purpose
Defines which images the repository builds — base distributions, desktop flavors and CPU architectures — and the software each resulting image contains.

## Requirements

### Requirement: Supported base images
The Dockerfile SHALL build from `BASE_IMAGE` (default `ubuntu:24.04`) and SHALL produce a working image for `ubuntu:24.04`, `ubuntu:26.04` and `debian:13`. Any other base SHALL fail the build with a message naming the unsupported distribution unless it is Ubuntu or Debian.

#### Scenario: Debian build
- **WHEN** `docker build --build-arg BASE_IMAGE=debian:13 .` runs
- **THEN** the build succeeds and the container shows an Xfce desktop in the browser

#### Scenario: Unsupported distribution
- **WHEN** `BASE_IMAGE=fedora:43` is used
- **THEN** the build fails with a message that only Ubuntu and Debian are supported

### Requirement: Desktop flavors
The build argument `FLAVOR` SHALL select `xfce4` (default) or `gnome`, install that desktop, and record it in the image so the runtime starts the matching session. Any other value SHALL fail the build with a message listing the supported flavors.

#### Scenario: Xfce image
- **WHEN** the image is built with `FLAVOR=xfce4` or without `FLAVOR`
- **THEN** the container shows an Xfce desktop

#### Scenario: Removed flavor
- **WHEN** the image is built with `FLAVOR=lxde`
- **THEN** the build fails with a message naming `xfce4` and `gnome`

### Requirement: Architectures
The Dockerfile SHALL build natively for `linux/amd64` and `linux/arm64` with `docker buildx build --platform`, without per-architecture Dockerfiles or QEMU helper stages.

#### Scenario: arm64 build
- **WHEN** the image is built with `--platform linux/arm64`
- **THEN** `vncd` in the image is an aarch64 executable and the desktop starts

### Requirement: Bundled software
Every image SHALL contain TigerVNC `Xvnc`, `xrandr`, sudo, a terminal for the flavor, `vim-tiny`, the WenQuanYi Zen Hei font, and Chromium as its web browser (from the xtradeb PPA on Ubuntu, from the archive on Debian). Images SHALL NOT install Xvfb or x11vnc. ffmpeg SHALL be installed only when the build argument `VIDEO` is `true`; its default is `false`. The runtime image SHALL NOT contain Python, Node.js, nginx or supervisord installed by this build.

#### Scenario: No interpreter stack
- **WHEN** `which python3 node nginx supervisord` runs in a fresh container
- **THEN** none of them is found, unless the base image or a desktop package dependency installed python3

#### Scenario: Browser present
- **WHEN** the desktop menu or dock is opened on any supported image
- **THEN** a Chromium entry starts a working browser

#### Scenario: VNC server
- **WHEN** `which Xvnc xrandr Xvfb x11vnc` runs in a fresh container
- **THEN** `Xvnc` and `xrandr` are found and `Xvfb` and `x11vnc` are not

#### Scenario: Default image without ffmpeg
- **WHEN** the image is built without `VIDEO`
- **THEN** `which ffmpeg` finds nothing in the container

#### Scenario: Video build
- **WHEN** the image is built with `--build-arg VIDEO=true`
- **THEN** `which ffmpeg` prints a path in the container

### Requirement: Published images
On every push to `develop`, CI SHALL build `xfce4` on `ubuntu:24.04`, `ubuntu:26.04` and `debian:13`, and `gnome` on `ubuntu:24.04` and `debian:13`, each for `linux/amd64` and `linux/arm64`, run a smoke test of the default and the `VIDEO=true` image, and only then publish multi-arch images to `ghcr.io/fcwu/docker-ubuntu-vnc-desktop` tagged `<distro>-<version>-<flavor>` and `<distro>-<version>-<flavor>-video`, with `latest` pointing at `ubuntu-24.04-xfce4`. Pull requests SHALL build and test without publishing.

#### Scenario: Pull the default tag
- **WHEN** `docker pull ghcr.io/fcwu/docker-ubuntu-vnc-desktop:latest` runs on an arm64 host after a push to `develop`
- **THEN** it pulls an arm64 image that starts an Xfce desktop on Ubuntu 24.04

#### Scenario: Pull a GNOME tag
- **WHEN** `docker pull ghcr.io/fcwu/docker-ubuntu-vnc-desktop:debian-13-gnome` runs after a push to `develop`
- **THEN** an image for the host architecture is pulled and starts GNOME Shell

#### Scenario: Failed smoke test
- **WHEN** one image of a push fails its smoke test
- **THEN** no tag of that base and flavor is updated

### Requirement: GNOME flavor
The build argument `FLAVOR=gnome` SHALL install GNOME Shell for `ubuntu:24.04` and `debian:13`. On Ubuntu the image SHALL use the Ubuntu session and Ubuntu's default look: Yaru theme and icons, the Ubuntu wallpaper and the Ubuntu dock. On Debian it SHALL use the GNOME session with Debian's defaults. On `ubuntu:26.04` the build SHALL fail with a message that GNOME there has no X11 session.

#### Scenario: Ubuntu GNOME build
- **WHEN** the image is built with `--build-arg FLAVOR=gnome` on `ubuntu:24.04`
- **THEN** the build succeeds and the browser client shows GNOME Shell with the Ubuntu wallpaper and dock

#### Scenario: Debian GNOME build
- **WHEN** the image is built with `--build-arg BASE_IMAGE=debian:13 --build-arg FLAVOR=gnome`
- **THEN** the build succeeds and the browser client shows GNOME Shell

#### Scenario: Unsupported base
- **WHEN** the image is built with `--build-arg BASE_IMAGE=ubuntu:26.04 --build-arg FLAVOR=gnome`
- **THEN** the build fails and the output says GNOME on that base has no X11 session

### Requirement: GNOME dock
In the `gnome` flavor the dock SHALL show Chromium, Files and Terminal from the first start of the session.

#### Scenario: First start
- **WHEN** a new container of a `gnome` image is opened in the browser
- **THEN** the dock shows Chromium, Files and Terminal without user action

### Requirement: Single workspace
Every image SHALL set one workspace as the system default for both the `xfce4` and `gnome` flavors, so a new container shows one workspace for root and for a user created with `USER=`. The default SHALL NOT stop a user from adding workspaces with the desktop's own settings. The `xfce4` default panel SHALL NOT show a workspace switcher.

#### Scenario: New Xfce container
- **WHEN** a new container of an `xfce4` image starts, with or without `USER=doro`
- **THEN** `xprop -root _NET_NUMBER_OF_DESKTOPS` on display `:1` reports 1 and the panel shows no workspace switcher

#### Scenario: New GNOME container
- **WHEN** a new container of a `gnome` image on `ubuntu:24.04` or `debian:13` starts, with or without `USER=doro`
- **THEN** `xprop -root _NET_NUMBER_OF_DESKTOPS` on display `:1` reports 1, and the dock and the overview work

#### Scenario: User adds workspaces
- **WHEN** a user raises the number of workspaces in Xfce's Workspaces settings (xfconf `xfwm4` `/general/workspace_count`)
- **THEN** the desktop shows that number of workspaces
- **WHEN** a user of a `gnome` container runs `gsettings set org.gnome.desktop.wm.preferences num-workspaces 3`, or turns dynamic workspaces back on with `gsettings set org.gnome.mutter dynamic-workspaces true`
- **THEN** the desktop shows three workspaces, or GNOME's dynamic workspaces
