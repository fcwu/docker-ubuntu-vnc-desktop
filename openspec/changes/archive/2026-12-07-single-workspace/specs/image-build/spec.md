## ADDED Requirements

### Requirement: Single workspace
Every image SHALL set one workspace as the system default for both the `xfce4` and `gnome` flavors, so a new container shows one workspace for root and for a user created with `USER=`. The default SHALL NOT stop a user from adding workspaces with the desktop's own settings. The `xfce4` default panel SHALL NOT show a workspace switcher.

#### Scenario: New Xfce container
- **WHEN** a new container of an `xfce4` image starts, with or without `USER=doro`
- **THEN** `xprop -root _NET_NUMBER_OF_DESKTOPS` on display `:1` reports 1 and the panel shows no workspace switcher

#### Scenario: New GNOME container
- **WHEN** a new container of a `gnome` image on `ubuntu:24.04` or `debian:13` starts, with or without `USER=doro`
- **THEN** `xprop -root _NET_NUMBER_OF_DESKTOPS` on display `:1` reports 1, and the dock and the overview work

#### Scenario: User adds workspaces
- **WHEN** a user raises the number of workspaces in Xfce's Workspaces settings (xfconf `xfwm4` `/general/workspace_count`)
- **THEN** the desktop shows that number of workspaces
- **WHEN** a user of a `gnome` container runs `gsettings set org.gnome.desktop.wm.preferences num-workspaces 3`, or turns dynamic workspaces back on with `gsettings set org.gnome.mutter dynamic-workspaces true`
- **THEN** the desktop shows three workspaces, or GNOME's dynamic workspaces
