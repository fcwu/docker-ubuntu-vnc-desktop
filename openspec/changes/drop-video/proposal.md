## Why

The `-video` images exist only to bring sound and a smoother picture to the X11 desktops: an FLV stream from ffmpeg, with sound from an ALSA loopback that needs the host's `snd-aloop` module and `--device /dev/snd`. The Wayland desktops now do both over WebRTC with no host setup. Keeping the FLV path doubles the X11 images, the CI matrix and the docs for a feature that has a better replacement.

The default tag also still points at Ubuntu 24.04 while 26.04 is the current LTS.

## What Changes

- **BREAKING** No more `-video` images: the `VIDEO` build argument, ffmpeg in the X11 images, video mode (`?video`), `/api/live.flv`, `ALSADEV`, the ALSA loopback and the "Web Browser (Sound)" launcher are removed. For video and sound, use `labwc` or `gnome` on `ubuntu:26.04`.
- **BREAKING** `<release>` and `latest` point at `ubuntu-26.04-xfce4` instead of `ubuntu-24.04-xfce4`.
- `/api/state` no longer reports `videoAvailable`.
- README explains the `labwc` flavor as the way to get video and sound, next to GNOME on Ubuntu 26.04.

## Capabilities

### New Capabilities

### Modified Capabilities
- `image-build`: no `VIDEO` build, no `-video` tags, `latest` on Ubuntu 26.04 xfce4.
- `web-gateway`: video mode and `/api/live.flv` removed; `videoAvailable` removed from the state API.

## Impact

- `Dockerfile`, `docker/install-packages.sh`, `Makefile`, `.github/workflows/ci.yml`
- `vncd`: `config.rs` (`ALSADEV`, ffmpeg lookup stays for WebRTC), `state.rs`, `web.rs` (`/api/live.flv`), `setup.rs` (`/dev/snd`)
- `frontend`: `index.html`, `app.js`, `video.html`, `scripts/flv.min.js`
- `rootfs`: `.asoundrc`, the Chromium sound launcher
- README, DEVELOPMENT.md, ARCHITECTURE.md
- Users of `-video` tags or `?video` move to `ubuntu-26.04-labwc` or `ubuntu-26.04-gnome`; users of `latest` get Ubuntu 26.04.
