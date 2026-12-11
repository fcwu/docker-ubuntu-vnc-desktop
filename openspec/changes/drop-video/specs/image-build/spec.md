## MODIFIED Requirements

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
Pull requests and pushes to `main` SHALL build `xfce4` on `ubuntu:24.04`, `ubuntu:26.04` and `debian:13`, `gnome` on `ubuntu:24.04`, `ubuntu:26.04` and `debian:13`, and `labwc` on `ubuntu:26.04`, each for `linux/amd64` and `linux/arm64`, and run a smoke test of each image, without publishing. A release tag such as `5.1.0` or `v5.1.0`, or the monthly scheduled release from `main`, SHALL publish them only after every smoke test passed, as multi-arch images in `ghcr.io/fcwu/docker-ubuntu-vnc-desktop` tagged `<release>-<distro>-<version>-<flavor>`, then `<release>` and `latest` pointing at `ubuntu-26.04-xfce4`. No tag ending in `-video` SHALL be published.

#### Scenario: Pull the default tag
- **WHEN** `docker pull ghcr.io/fcwu/docker-ubuntu-vnc-desktop:latest` runs on an arm64 host after a release
- **THEN** it pulls an arm64 image that starts an Xfce desktop on Ubuntu 26.04

#### Scenario: Pull a GNOME tag
- **WHEN** `docker pull ghcr.io/fcwu/docker-ubuntu-vnc-desktop:<release>-debian-13-gnome` runs after a release
- **THEN** an image for the host architecture is pulled and starts GNOME Shell

#### Scenario: Pull a Wayland tag
- **WHEN** `docker pull ghcr.io/fcwu/docker-ubuntu-vnc-desktop:<release>-ubuntu-26.04-labwc` runs after a release
- **THEN** an image for the host architecture is pulled and starts labwc

#### Scenario: Pull GNOME on Wayland
- **WHEN** `docker pull ghcr.io/fcwu/docker-ubuntu-vnc-desktop:<release>-ubuntu-26.04-gnome` runs after a release
- **THEN** an image for the host architecture is pulled and starts GNOME Shell on Wayland

#### Scenario: No video tags
- **WHEN** a release is published
- **THEN** no tag of that release ends in `-video`

#### Scenario: Failed smoke test
- **WHEN** one image of a release fails its smoke test
- **THEN** no tag of that release is published
