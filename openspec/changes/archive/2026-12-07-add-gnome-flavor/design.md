## Context

The runtime starts Xvfb, a desktop session and x11vnc as one restartable group, with no systemd and no logind in the container. The GNOME prototype (branch `prototype/gnome-flavor`, `PROTOTYPE-GNOME.md`) found what GNOME needs on top of that. The same change trims the flavor and base matrix.

## Goals / Non-Goals

**Goals:**
- GNOME Shell with the distribution's default look on Ubuntu 24.04 and Debian 13, amd64 and arm64.
- Same behavior as Xfce: adaptive resize, `USER`, VNC and video mode.
- One light and one full desktop; supported bases are those with security support.

**Non-Goals:**
- Ubuntu 26.04 / GNOME 50 (Wayland only; needs Mutter headless and gnome-remote-desktop).
- Running systemd or logind in the container.
- Power management, screen lock and other features that depend on logind.
- Deleting already published tags from GHCR.

## Decisions

### Which flavors stay
Xfce stays as the light desktop: it is actively released (4.20 in 2024-12) and works the same on every base. LXQt is also maintained, but keeping both light desktops doubles the matrix for one use case. LXDE goes first: it receives no feature releases and needs an lxpanel workaround on Ubuntu. Xfce becomes the default because the default must exist on every base, which rules out GNOME.

### OPENBOX_ARGS
The variable only extended the openbox command line of the LXDE flavor. Xfce and GNOME have their own autostart (`~/.config/autostart`), and the runtime already supports extra supervised programs. The variable is removed; vncd ignores it like any other unknown variable.

### Session command
`dbus-launch --exit-with-session gnome-session --disable-acceleration-check` as the desktop user, with `--session=ubuntu` and `XDG_CURRENT_DESKTOP=ubuntu:GNOME` when `/usr/share/xsessions/ubuntu-xorg.desktop` exists, and the plain GNOME session otherwise. gnome-session falls back to its non-systemd startup when systemd is not on the bus. `--disable-acceleration-check` keeps it from refusing llvmpipe.

### System bus
GNOME Shell and gnome-settings-daemon call the system bus at startup. `vncd` runs `dbus-daemon --system --nofork --nopidfile` in the X group before the session, ready when `/run/dbus/system_bus_socket` exists. Restarting it with the group on resize is harmless.

### logind
GNOME Shell picks its systemd login manager when `/run/systemd/seats` exists and crashes when logind does not answer. The systemd package creates that directory at build time, and `/run` is part of the image layer, so `vncd` removes it at startup for this flavor instead of relying on the build.

### Required components
gnome-settings-daemon's power plugin exits without logind; while it is a required component the session ends in the failure screen. The build removes `org.gnome.SettingsDaemon.Power` from `RequiredComponents` in the installed session files.

### Dock favorites
A gschema override sets the favorites to `chromium.desktop`, `org.gnome.Nautilus.desktop`, `org.gnome.Terminal.desktop`; the Ubuntu defaults point to snaps that are not installed. `ubuntu-settings` sets the favorites in a `[org.gnome.shell:ubuntu]` section, which wins over a plain section in the Ubuntu session, so the override sets both sections.

## Risks / Trade-offs

- [Users on `latest` get a different desktop] → README lists the change; the last LXDE image stays pullable under its old tag.
- [GNOME updates may add new logind dependencies] → CI smoke-tests every gnome image and checks that gnome-shell is running after start.
- [Software rendering] → llvmpipe is enough for the shell; measured idle CPU matches the light desktop and toggling the overview peaks at about 13 % of one core.
