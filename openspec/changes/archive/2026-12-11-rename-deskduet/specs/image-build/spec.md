## MODIFIED Requirements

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
