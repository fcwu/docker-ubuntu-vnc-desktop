## Why

Both desktop flavors start with several workspaces: Xfce with four, GNOME with dynamic workspaces. On a Mac touchpad an accidental swipe or scroll in the browser client moves the desktop to another workspace, and it is hard to find the way back (issue #283). Most users of a desktop in a browser tab need one workspace.

## What Changes

- Every image starts with one workspace on `xfce4` and `gnome`.
- Xfce: the system xfconf default for `xfwm4` sets `workspace_count` to 1, and the workspace switcher (pager) is dropped from the default panel.
- GNOME: the image's gschema override (`90_vncd.gschema.override`) turns off dynamic workspaces, also in the `GNOME` and `ubuntu` desktop sections that GNOME Shell and `ubuntu-settings` set, and sets `num-workspaces` to 1.
- These are system defaults, so root and a user created with `USER=` get them, and a user can still add workspaces in the desktop's own settings: Xfce's Workspaces settings, or the GSettings keys in `gnome`, whose images ship no Settings app.
- CI's smoke test checks `_NET_NUMBER_OF_DESKTOPS` is 1.

## Capabilities

### New Capabilities

### Modified Capabilities
- `image-build`: the image sets one workspace as the default for both flavors.

## Impact

- `docker/install-packages.sh`, `.github/workflows/ci.yml`.
- No change to `vncd`.
