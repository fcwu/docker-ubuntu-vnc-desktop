## Why

Images set no `LANG`, so the desktop runs in the `C` (ASCII) locale. GNOME Terminal refuses to start in a non-UTF-8 locale ("Non UTF-8 locale (ANSI_X3.4-1968) is not supported!", exit 8), so the terminal in the `gnome` dock does nothing when clicked. Other programs show non-ASCII file names and text wrongly in the same locale.

## What Changes

- Every image sets `LANG=C.UTF-8` by default. The `C.UTF-8` locale ships with glibc on Ubuntu and Debian, so no locale package is added.
- A `LANG` given with `docker run -e` still overrides the default.
- CI's smoke test checks that the desktop session runs in a UTF-8 locale and, for `gnome`, that GNOME Terminal opens a window.

## Capabilities

### New Capabilities

### Modified Capabilities
- `desktop-runtime`: the desktop session runs in a UTF-8 locale.

## Impact

- `Dockerfile`, `.github/workflows/ci.yml`, README environment variables table.
- No change to `vncd`.
