## 1. Image

- [x] 1.1 Xfce: write the system `xfwm4.xml` xfconf default with `workspace_count` 1 and drop the pager from the default panel in `docker/install-packages.sh`
- [x] 1.2 GNOME: add `dynamic-workspaces = false` (plain, `:GNOME` and `:ubuntu` sections) and `num-workspaces = 1` to `90_vncd.gschema.override`
- [x] 1.3 Verify `_NET_NUMBER_OF_DESKTOPS` is 1 as root and as `USER=doro` on `ubuntu:24.04` `xfce4`, `ubuntu:24.04` `gnome` and `debian:13` `gnome`, and check the dock and overview in GNOME; save screenshots under `screenshots/`

## 2. CI

- [x] 2.1 Smoke test: check `_NET_NUMBER_OF_DESKTOPS` is 1; verify with actionlint
