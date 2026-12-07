## 1. Image

- [x] 1.1 Set `LANG=C.UTF-8` in the `Dockerfile` runtime environment; verify `gnome-terminal` opens a window in a fresh Ubuntu 24.04 `gnome` container and `locale` reports `C.UTF-8` in `xfce4`
- [x] 1.2 Document `LANG` in the README environment variables table

## 2. CI

- [x] 2.1 Smoke test: check the session's `LANG` is UTF-8 and, for `gnome`, that `gnome-terminal` starts its server; verify with actionlint
