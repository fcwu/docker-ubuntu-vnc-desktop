## 1. Runtime

- [x] 1.1 Add the `gnome` desktop to the configuration and its program set (system bus, gnome-session with the Ubuntu or GNOME session); verify unit tests for both session variants
- [x] 1.2 Remove `/run/systemd/seats` and create `/run/dbus` at startup for `gnome`; verify `gnome-shell` keeps running in a container
- [x] 1.3 Remove the `lxde` and `lxqt` desktops and `OPENBOX_ARGS`, default to `xfce4`; verify `cargo test` and clippy

## 2. Image

- [x] 2.1 Install GNOME per distribution in `install-packages.sh`, fail on Ubuntu 26.04, drop the power plugin from required components, set dock favorites; verify builds for Ubuntu 24.04 and Debian 13, and the failure message on 26.04
- [x] 2.2 Fix the empty dock on first start and the missing quick-settings icons; verify in Chrome on a fresh container
- [x] 2.3 Remove the LXDE and LXQt install paths and the lxpanel workaround; `FLAVOR` defaults to `xfce4` in the script, Dockerfile and Makefile; verify a default build shows Xfce
- [x] 2.4 Give xfdesktop a default backdrop for the Xvfb monitor `screen`, install the SVG pixbuf loader it needs, and install `sensible-utils` so the Xfce web browser launcher finds Chromium on Debian; verify the Xfce wallpaper and the dock browser on Ubuntu 24.04, 26.04 and Debian 13

## 3. Verification and delivery

- [x] 3.1 Open each image in Chrome (Claude in Chrome): Xfce on Ubuntu 24.04, 26.04 and Debian 13, GNOME on Ubuntu 24.04 and Debian 13; check desktop, Chromium, resize, and for GNOME the dock and `USER=doro`; save screenshots under `screenshots/`
- [x] 3.2 CI matrix: bases `ubuntu:24.04`, `ubuntu:26.04`, `debian:13`; flavors `xfce4`, `gnome` without 26.04 gnome; `latest` = `ubuntu-24.04-xfce4`; verify with actionlint
- [x] 3.3 README, ARCHITECTURE.md, DEVELOPMENT.md: tags, flavors, bases, removed variables, cost of GNOME; remove obsolete screenshots; verify `openspec validate add-gnome-flavor --strict`
