## Why

Users ask for the normal Ubuntu desktop, GNOME Shell with the Ubuntu look. A prototype on the `prototype/gnome-flavor` branch showed that GNOME 46 runs under Xvfb and x11vnc without systemd once three container gaps are closed.

Adding a fourth flavor to four bases would mean 16 images, each with a `-video` variant, for two architectures. Most of them carry little value:

- LXDE gets maintenance fixes only; lxpanel and pcmanfm have had no release in 2025–26, and the Ubuntu build already needs a workaround for a broken lxpanel pager.
- LXQt is maintained, but it fills the same role as Xfce: a light desktop. Two light desktops double CI time for no new use case.
- Debian 12 left regular security support in 2026-07.

This change adds GNOME and cuts the matrix to one light desktop (Xfce) and one full desktop (GNOME).

## What Changes

- Add `FLAVOR=gnome`. On Ubuntu it installs the Ubuntu session with `ubuntu-settings`, the Ubuntu wallpapers, Yaru and the Ubuntu dock; on Debian it installs the GNOME session with Debian's defaults. The dock shows Chromium, Files and Terminal.
- `vncd` starts a system D-Bus daemon and `gnome-session` for this flavor and removes `/run/systemd/seats` at startup; the image drops the gnome-settings-daemon power plugin from the session's required components.
- GNOME is supported on `ubuntu:24.04` and `debian:13`. `ubuntu:26.04` ships GNOME 50, which has no X11 session; the build fails there with a message that says so.
- **BREAKING**: remove the `lxde` and `lxqt` flavors. `FLAVOR` defaults to `xfce4`.
- **BREAKING**: remove `debian:12` from the supported bases.
- **BREAKING**: remove `OPENBOX_ARGS`; it only affected the LXDE openbox command line.
- `latest` points at `ubuntu-24.04-xfce4`. CI builds five base/flavor pairs: Xfce on `ubuntu:24.04`, `ubuntu:26.04` and `debian:13`, GNOME on `ubuntu:24.04` and `debian:13`. Tags published earlier for the removed flavors and base stay on GHCR but are no longer updated.

## Capabilities

### New Capabilities

### Modified Capabilities
- `image-build`: flavors become `xfce4` and `gnome`, bases drop `debian:12`, the published tag set and `latest` change.
- `desktop-runtime`: the process sets for `xfce4` and `gnome`; `OPENBOX_ARGS` is removed.

## Impact

- Code: `vncd/src/config.rs`, `programs.rs`, `setup.rs`; `docker/install-packages.sh`, `Dockerfile`, `Makefile`; `.github/workflows/ci.yml`; README, ARCHITECTURE.md, DEVELOPMENT.md.
- Users of `latest` move from LXDE to Xfce. Users of `lxde`, `lxqt` or `debian-12` tags keep the last published image until they switch.
- Compressed, `gnome` images are about 200 MB larger than `xfce4`; at idle they use about 460 MiB of memory against 130 MiB.
