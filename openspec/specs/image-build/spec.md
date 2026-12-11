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
The build argument `FLAVOR` SHALL select `xfce4` (default), `gnome` or `labwc`, install that desktop, and record it in the image so the runtime starts the matching session. `gnome` SHALL run on X11 on `ubuntu:24.04` and `debian:13`, and on Wayland on `ubuntu:26.04`. Any other value SHALL fail the build with a message listing the supported flavors.

#### Scenario: Xfce image
- **WHEN** the image is built with `FLAVOR=xfce4` or without `FLAVOR`
- **THEN** the container shows an Xfce desktop

#### Scenario: Wayland image
- **WHEN** the image is built with `FLAVOR=labwc`
- **THEN** the container shows a labwc desktop with a waybar panel

#### Scenario: GNOME on Wayland image
- **WHEN** the image is built with `BASE_IMAGE=ubuntu:26.04` and `FLAVOR=gnome`
- **THEN** the container shows GNOME Shell with the Ubuntu dock, and no X server runs except Xwayland

#### Scenario: Removed flavor
- **WHEN** the image is built with `FLAVOR=lxde`
- **THEN** the build fails with a message naming `xfce4`, `gnome` and `labwc`

### Requirement: Architectures
The Dockerfile SHALL build natively for `linux/amd64` and `linux/arm64` with `docker buildx build --platform`, without per-architecture Dockerfiles or QEMU helper stages.

#### Scenario: arm64 build
- **WHEN** the image is built with `--platform linux/arm64`
- **THEN** `vncd` in the image is an aarch64 executable and the desktop starts

### Requirement: Bundled software
Every image SHALL contain sudo, a terminal for the flavor, `vim-tiny`, the WenQuanYi Zen Hei font, and Chromium as its web browser (from the xtradeb PPA on Ubuntu, from the archive on Debian). The X11 images (`xfce4`, and `gnome` on `ubuntu:24.04` and `debian:13`) SHALL contain TigerVNC `Xvnc` and `xrandr`, and SHALL NOT contain ffmpeg. The `labwc` image SHALL contain labwc, wayvnc, wlr-randr, waybar, foot, Xwayland, PipeWire, WirePlumber, pipewire-pulse and ffmpeg. The `gnome` image on `ubuntu:26.04` SHALL contain GNOME Shell, Xwayland, PipeWire, WirePlumber, pipewire-pulse and ffmpeg. Neither Wayland image SHALL contain `Xvnc`. Images SHALL NOT install Xvfb or x11vnc. The build SHALL NOT accept a `VIDEO` build argument as a way to change the image. The runtime image SHALL NOT contain Python, Node.js, nginx or supervisord installed by this build.

#### Scenario: No interpreter stack
- **WHEN** `which python3 node nginx supervisord` runs in a fresh container
- **THEN** none of them is found, unless the base image or a desktop package dependency installed python3

#### Scenario: Browser present
- **WHEN** the desktop menu or dock is opened on any supported image
- **THEN** a Chromium entry starts a working browser

#### Scenario: VNC server
- **WHEN** `which Xvnc xrandr Xvfb x11vnc ffmpeg` runs in a fresh X11 container
- **THEN** `Xvnc` and `xrandr` are found and `Xvfb`, `x11vnc` and `ffmpeg` are not

#### Scenario: Wayland VNC server
- **WHEN** `which labwc wayvnc wlr-randr ffmpeg Xvnc` runs in a fresh `labwc` container
- **THEN** all are found except `Xvnc`

#### Scenario: GNOME on Wayland packages
- **WHEN** `which gnome-shell Xwayland ffmpeg Xvnc wayvnc` runs in a fresh `gnome` container on `ubuntu:26.04`
- **THEN** `gnome-shell`, `Xwayland` and `ffmpeg` are found and `Xvnc` and `wayvnc` are not

#### Scenario: Default image without ffmpeg
- **WHEN** an X11 image is built
- **THEN** `which ffmpeg` finds nothing in the container

#### Scenario: Video build
- **WHEN** an X11 image is built with `--build-arg VIDEO=true`
- **THEN** the image is the same as without it and `which ffmpeg` finds nothing

### Requirement: Published images
Pull requests and pushes to `main` SHALL build `xfce4` on `ubuntu:24.04`, `ubuntu:26.04` and `debian:13`, `gnome` on `ubuntu:24.04`, `ubuntu:26.04` and `debian:13`, and `labwc` on `ubuntu:26.04`, each for `linux/amd64` and `linux/arm64`, and run a smoke test of each image, without publishing. A release tag such as `5.1.0` or `v5.1.0`, or the monthly scheduled release from `main`, SHALL publish them only after every smoke test passed, as multi-arch images in `ghcr.io/fcwu/deskduet` tagged `<release>-<distro>-<version>-<flavor>`, then `<release>` and `latest` pointing at `ubuntu-26.04-xfce4`. No tag ending in `-video` SHALL be published. Releases SHALL NOT push to `ghcr.io/fcwu/docker-ubuntu-vnc-desktop`, the package name used up to 6.x; its existing tags stay as they are.

#### Scenario: Pull the default tag
- **WHEN** `docker pull ghcr.io/fcwu/deskduet:latest` runs on an arm64 host after a release
- **THEN** it pulls an arm64 image that starts an Xfce desktop on Ubuntu 26.04

#### Scenario: Pull a GNOME tag
- **WHEN** `docker pull ghcr.io/fcwu/deskduet:<release>-debian-13-gnome` runs after a release
- **THEN** an image for the host architecture is pulled and starts GNOME Shell

#### Scenario: Pull a Wayland tag
- **WHEN** `docker pull ghcr.io/fcwu/deskduet:<release>-ubuntu-26.04-labwc` runs after a release
- **THEN** an image for the host architecture is pulled and starts labwc

#### Scenario: Pull GNOME on Wayland
- **WHEN** `docker pull ghcr.io/fcwu/deskduet:<release>-ubuntu-26.04-gnome` runs after a release
- **THEN** an image for the host architecture is pulled and starts GNOME Shell on Wayland

#### Scenario: No video tags
- **WHEN** a release is published
- **THEN** no tag of that release ends in `-video`

#### Scenario: Failed smoke test
- **WHEN** one image of a release fails its smoke test
- **THEN** no tag of that release is published

#### Scenario: Old package name
- **WHEN** release 7.0.0 or later is published
- **THEN** `ghcr.io/fcwu/deskduet` has its tags and `ghcr.io/fcwu/docker-ubuntu-vnc-desktop` gets no new tag

### Requirement: GNOME flavor
The build argument `FLAVOR=gnome` SHALL install GNOME Shell for `ubuntu:24.04`, `ubuntu:26.04` and `debian:13`. On Ubuntu the image SHALL use the Ubuntu session and Ubuntu's default look: Yaru theme and icons, the Ubuntu wallpaper and the Ubuntu dock. On Debian it SHALL use the GNOME session with Debian's defaults. On `ubuntu:26.04` the image SHALL NOT need a GPU, `/dev/dri`, `/dev/fuse` or a kernel module.

#### Scenario: Ubuntu GNOME build
- **WHEN** the image is built with `--build-arg FLAVOR=gnome` on `ubuntu:24.04` or `ubuntu:26.04`
- **THEN** the build succeeds and the browser client shows GNOME Shell with the Ubuntu wallpaper and dock

#### Scenario: Debian GNOME build
- **WHEN** the image is built with `--build-arg BASE_IMAGE=debian:13 --build-arg FLAVOR=gnome`
- **THEN** the build succeeds and the browser client shows GNOME Shell

#### Scenario: Unsupported base
- **WHEN** the image is built with `--build-arg BASE_IMAGE=ubuntu:22.04 --build-arg FLAVOR=gnome`
- **THEN** the build fails with a message naming the supported bases

#### Scenario: No devices on Wayland
- **WHEN** a `gnome` container on `ubuntu:26.04` runs with plain `docker run`, without `--privileged` or `--device`
- **THEN** GNOME Shell starts and the browser client shows it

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

#### Scenario: New GNOME on Wayland container
- **WHEN** a new container of a `gnome` image on `ubuntu:26.04` starts, with or without `USER=doro`
- **THEN** as the desktop user `gsettings get org.gnome.mutter dynamic-workspaces` prints `false` and `gsettings get org.gnome.desktop.wm.preferences num-workspaces` prints `1`, and the dock and the overview work

#### Scenario: User adds workspaces
- **WHEN** a user raises the number of workspaces in Xfce's Workspaces settings (xfconf `xfwm4` `/general/workspace_count`)
- **THEN** the desktop shows that number of workspaces

### Requirement: Wayland flavor
The `labwc` flavor SHALL be built on `ubuntu:26.04` only; on any other base the build SHALL fail with a message naming Ubuntu 26.04. The `labwc` image SHALL configure labwc with a root menu that starts the terminal and Chromium, window decorations, a wallpaper and a waybar panel with a launcher, a task list, a clock and a volume indicator. Programs SHALL use the Yaru GTK theme, icon theme and cursor and the Ubuntu font, and the window decorations and panel SHALL use Yaru's colours. The background SHALL be a plain colour, and the image SHALL carry no wallpaper pictures. Chromium SHALL run as a native Wayland client. X11 programs SHALL run through Xwayland without extra configuration. A PipeWire drop-in SHALL create a null sink named `vncd` and make it the default sink. The image SHALL NOT need `/dev/dri`, `/dev/snd` or a kernel module.

#### Scenario: Unsupported base
- **WHEN** the image is built with `BASE_IMAGE=debian:13` and `FLAVOR=labwc`
- **THEN** the build fails with a message that the flavor needs Ubuntu 26.04

#### Scenario: Native Wayland browser
- **WHEN** Chromium is started from the panel
- **THEN** its process runs with `--ozone-platform=wayland` and its window appears in the panel's task list

#### Scenario: Yaru theme
- **WHEN** a GTK program asks GSettings for `org.gnome.desktop.interface gtk-theme`
- **THEN** the theme is `Yaru`

#### Scenario: X11 program
- **WHEN** `xeyes` or another X11 program is started in the terminal
- **THEN** its window appears on the desktop

#### Scenario: Default sound output
- **WHEN** `pactl get-default-sink` runs as the desktop user
- **THEN** it prints `vncd`
