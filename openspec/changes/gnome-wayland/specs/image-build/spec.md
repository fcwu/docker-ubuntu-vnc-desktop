## MODIFIED Requirements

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

### Requirement: Bundled software
Every image SHALL contain sudo, a terminal for the flavor, `vim-tiny`, the WenQuanYi Zen Hei font, and Chromium as its web browser (from the xtradeb PPA on Ubuntu, from the archive on Debian). The X11 images (`xfce4`, and `gnome` on `ubuntu:24.04` and `debian:13`) SHALL contain TigerVNC `Xvnc` and `xrandr`. The `labwc` image SHALL contain labwc, wayvnc, wlr-randr, waybar, foot, Xwayland, PipeWire, WirePlumber, pipewire-pulse and ffmpeg. The `gnome` image on `ubuntu:26.04` SHALL contain GNOME Shell, Xwayland, PipeWire, WirePlumber, pipewire-pulse and ffmpeg. Neither Wayland image SHALL contain `Xvnc`. Images SHALL NOT install Xvfb or x11vnc. In the X11 images ffmpeg SHALL be installed only when the build argument `VIDEO` is `true`; its default is `false`. The runtime image SHALL NOT contain Python, Node.js, nginx or supervisord installed by this build.

#### Scenario: No interpreter stack
- **WHEN** `which python3 node nginx supervisord` runs in a fresh container
- **THEN** none of them is found, unless the base image or a desktop package dependency installed python3

#### Scenario: Browser present
- **WHEN** the desktop menu or dock is opened on any supported image
- **THEN** a Chromium entry starts a working browser

#### Scenario: VNC server
- **WHEN** `which Xvnc xrandr Xvfb x11vnc` runs in a fresh X11 container
- **THEN** `Xvnc` and `xrandr` are found and `Xvfb` and `x11vnc` are not

#### Scenario: Wayland VNC server
- **WHEN** `which labwc wayvnc wlr-randr ffmpeg Xvnc` runs in a fresh `labwc` container
- **THEN** all are found except `Xvnc`

#### Scenario: GNOME on Wayland packages
- **WHEN** `which gnome-shell Xwayland ffmpeg Xvnc wayvnc` runs in a fresh `gnome` container on `ubuntu:26.04`
- **THEN** `gnome-shell`, `Xwayland` and `ffmpeg` are found and `Xvnc` and `wayvnc` are not

#### Scenario: Default image without ffmpeg
- **WHEN** an X11 image is built without `VIDEO`
- **THEN** `which ffmpeg` finds nothing in the container

#### Scenario: Video build
- **WHEN** an X11 image is built with `--build-arg VIDEO=true`
- **THEN** `which ffmpeg` prints a path in the container

### Requirement: Published images
On every push to `develop`, CI SHALL build `xfce4` on `ubuntu:24.04`, `ubuntu:26.04` and `debian:13`, `gnome` on `ubuntu:24.04`, `ubuntu:26.04` and `debian:13`, and `labwc` on `ubuntu:26.04`, each for `linux/amd64` and `linux/arm64`, run a smoke test of each image and of the `VIDEO=true` image of the X11 flavors, and only then publish multi-arch images to `ghcr.io/fcwu/docker-ubuntu-vnc-desktop` tagged `<distro>-<version>-<flavor>`, plus `<distro>-<version>-<flavor>-video` for the X11 images, with `latest` pointing at `ubuntu-24.04-xfce4`. Pull requests SHALL build and test without publishing.

#### Scenario: Pull the default tag
- **WHEN** `docker pull ghcr.io/fcwu/docker-ubuntu-vnc-desktop:latest` runs on an arm64 host after a push to `develop`
- **THEN** it pulls an arm64 image that starts an Xfce desktop on Ubuntu 24.04

#### Scenario: Pull a GNOME tag
- **WHEN** `docker pull ghcr.io/fcwu/docker-ubuntu-vnc-desktop:debian-13-gnome` runs after a push to `develop`
- **THEN** an image for the host architecture is pulled and starts GNOME Shell

#### Scenario: Pull a Wayland tag
- **WHEN** `docker pull ghcr.io/fcwu/docker-ubuntu-vnc-desktop:ubuntu-26.04-labwc` runs after a push to `develop`
- **THEN** an image for the host architecture is pulled and starts labwc

#### Scenario: Pull GNOME on Wayland
- **WHEN** `docker pull ghcr.io/fcwu/docker-ubuntu-vnc-desktop:ubuntu-26.04-gnome` runs after a push to `develop`
- **THEN** an image for the host architecture is pulled and starts GNOME Shell on Wayland, and no `ubuntu-26.04-gnome-video` tag exists

#### Scenario: Failed smoke test
- **WHEN** one image of a push fails its smoke test
- **THEN** no tag of that base and flavor is updated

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
