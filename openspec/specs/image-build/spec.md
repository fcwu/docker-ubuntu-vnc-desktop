# image-build Specification

## Purpose
Defines which images the repository builds — base distributions, desktop flavors and CPU architectures — and the software each resulting image contains.

## Requirements

### Requirement: Supported base images
The Dockerfile SHALL build from `BASE_IMAGE` (default `ubuntu:24.04`) and SHALL produce a working image for `ubuntu:24.04`, `ubuntu:26.04`, `debian:12` and `debian:13`. Any other base SHALL fail the build with a message naming the unsupported distribution unless it is Ubuntu or Debian.

#### Scenario: Debian build
- **WHEN** `docker build --build-arg BASE_IMAGE=debian:13 .` runs
- **THEN** the build succeeds and the container shows an LXDE desktop in the browser

#### Scenario: Unsupported distribution
- **WHEN** `BASE_IMAGE=fedora:43` is used
- **THEN** the build fails with a message that only Ubuntu and Debian are supported

### Requirement: Desktop flavors
The build argument `FLAVOR` SHALL select `lxde` (default), `lxqt` or `xfce4`, install that desktop, and record it in the image so the runtime starts the matching session.

#### Scenario: Xfce image
- **WHEN** the image is built with `FLAVOR=xfce4`
- **THEN** the container shows an Xfce desktop

### Requirement: Architectures
The Dockerfile SHALL build natively for `linux/amd64` and `linux/arm64` with `docker buildx build --platform`, without per-architecture Dockerfiles or QEMU helper stages.

#### Scenario: arm64 build
- **WHEN** the image is built with `--platform linux/arm64`
- **THEN** `vncd` in the image is an aarch64 executable and the desktop starts

### Requirement: Bundled software
Every image SHALL contain Xvfb, x11vnc, sudo, a terminal for the flavor, `vim-tiny`, the WenQuanYi Zen Hei font, and Chromium as its web browser (from the xtradeb PPA on Ubuntu, from the archive on Debian). ffmpeg SHALL be installed only when the build argument `VIDEO` is `true`; its default is `false`. The runtime image SHALL NOT contain Python, Node.js, nginx or supervisord installed by this build.

#### Scenario: No interpreter stack
- **WHEN** `which python3 node nginx supervisord` runs in a fresh container
- **THEN** none of them is found, unless the base image or a desktop package dependency installed python3

#### Scenario: Browser present
- **WHEN** the desktop menu is opened on any supported image
- **THEN** at least one web browser entry starts a working browser

#### Scenario: Default image without ffmpeg
- **WHEN** the image is built without `VIDEO`
- **THEN** `which ffmpeg` finds nothing in the container

#### Scenario: Video build
- **WHEN** the image is built with `--build-arg VIDEO=true`
- **THEN** `which ffmpeg` prints a path in the container

### Requirement: Published images
On every push to `develop`, CI SHALL build each base and flavor for `linux/amd64` and `linux/arm64`, run a smoke test of the default and the `VIDEO=true` image, and only then publish multi-arch images to `ghcr.io/fcwu/docker-ubuntu-vnc-desktop` tagged `<distro>-<version>-<flavor>` and `<distro>-<version>-<flavor>-video`, with `latest` pointing at `ubuntu-24.04-lxde`. Pull requests SHALL build and test without publishing.

#### Scenario: Pull the default tag
- **WHEN** `docker pull ghcr.io/fcwu/docker-ubuntu-vnc-desktop:debian-13-xfce4` runs on an arm64 host after a push to `develop`
- **THEN** it pulls an arm64 image that starts an Xfce desktop

#### Scenario: Failed smoke test
- **WHEN** one image of a push fails its smoke test
- **THEN** no tag of that base and flavor is updated
