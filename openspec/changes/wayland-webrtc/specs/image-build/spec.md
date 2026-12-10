## MODIFIED Requirements

### Requirement: Desktop flavors
The build argument `FLAVOR` SHALL select `xfce4` (default), `gnome` or `labwc`, install that desktop, and record it in the image so the runtime starts the matching session. Any other value SHALL fail the build with a message listing the supported flavors.

#### Scenario: Xfce image
- **WHEN** the image is built with `FLAVOR=xfce4` or without `FLAVOR`
- **THEN** the container shows an Xfce desktop

#### Scenario: Wayland image
- **WHEN** the image is built with `FLAVOR=labwc`
- **THEN** the container shows a labwc desktop with a waybar panel

#### Scenario: Removed flavor
- **WHEN** the image is built with `FLAVOR=lxde`
- **THEN** the build fails with a message naming `xfce4`, `gnome` and `labwc`

### Requirement: Bundled software
Every image SHALL contain sudo, a terminal for the flavor, `vim-tiny`, the WenQuanYi Zen Hei font, and Chromium as its web browser (from the xtradeb PPA on Ubuntu, from the archive on Debian). The `xfce4` and `gnome` images SHALL contain TigerVNC `Xvnc` and `xrandr`. The `labwc` image SHALL contain labwc, wayvnc, wlr-randr, waybar, foot, Xwayland, PipeWire, WirePlumber, pipewire-pulse and ffmpeg, and SHALL NOT contain `Xvnc`. Images SHALL NOT install Xvfb or x11vnc. In the `xfce4` and `gnome` images ffmpeg SHALL be installed only when the build argument `VIDEO` is `true`; its default is `false`. The runtime image SHALL NOT contain Python, Node.js, nginx or supervisord installed by this build.

#### Scenario: No interpreter stack
- **WHEN** `which python3 node nginx supervisord` runs in a fresh container
- **THEN** none of them is found, unless the base image or a desktop package dependency installed python3

#### Scenario: Browser present
- **WHEN** the desktop menu or dock is opened on any supported image
- **THEN** a Chromium entry starts a working browser

#### Scenario: VNC server
- **WHEN** `which Xvnc xrandr Xvfb x11vnc` runs in a fresh `xfce4` or `gnome` container
- **THEN** `Xvnc` and `xrandr` are found and `Xvfb` and `x11vnc` are not

#### Scenario: Wayland VNC server
- **WHEN** `which labwc wayvnc wlr-randr ffmpeg Xvnc` runs in a fresh `labwc` container
- **THEN** all are found except `Xvnc`

#### Scenario: Default image without ffmpeg
- **WHEN** an `xfce4` or `gnome` image is built without `VIDEO`
- **THEN** `which ffmpeg` finds nothing in the container

#### Scenario: Video build
- **WHEN** the image is built with `--build-arg VIDEO=true`
- **THEN** `which ffmpeg` prints a path in the container

### Requirement: Published images
On every push to `develop`, CI SHALL build `xfce4` on `ubuntu:24.04`, `ubuntu:26.04` and `debian:13`, `gnome` on `ubuntu:24.04` and `debian:13`, and `labwc` on `ubuntu:26.04`, each for `linux/amd64` and `linux/arm64`, run a smoke test of each image and of the `VIDEO=true` image of the X11 flavors, and only then publish multi-arch images to `ghcr.io/fcwu/docker-ubuntu-vnc-desktop` tagged `<distro>-<version>-<flavor>`, plus `<distro>-<version>-<flavor>-video` for `xfce4` and `gnome`, with `latest` pointing at `ubuntu-24.04-xfce4`. Pull requests SHALL build and test without publishing.

#### Scenario: Pull the default tag
- **WHEN** `docker pull ghcr.io/fcwu/docker-ubuntu-vnc-desktop:latest` runs on an arm64 host after a push to `develop`
- **THEN** it pulls an arm64 image that starts an Xfce desktop on Ubuntu 24.04

#### Scenario: Pull a GNOME tag
- **WHEN** `docker pull ghcr.io/fcwu/docker-ubuntu-vnc-desktop:debian-13-gnome` runs after a push to `develop`
- **THEN** an image for the host architecture is pulled and starts GNOME Shell

#### Scenario: Pull a Wayland tag
- **WHEN** `docker pull ghcr.io/fcwu/docker-ubuntu-vnc-desktop:ubuntu-26.04-labwc` runs after a push to `develop`
- **THEN** an image for the host architecture is pulled and starts labwc

#### Scenario: Failed smoke test
- **WHEN** one image of a push fails its smoke test
- **THEN** no tag of that base and flavor is updated

## ADDED Requirements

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
