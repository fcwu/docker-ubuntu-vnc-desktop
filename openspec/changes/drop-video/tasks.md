## 1. Image

- [x] 1.1 Dockerfile: drop the `VIDEO` stage and the Chromium sound launcher handling
- [x] 1.2 `docker/install-packages.sh`: drop `alsa-utils` from the X11 packages and the VIDEO comments
- [x] 1.3 `rootfs`: remove `.asoundrc`, `chromium-browser-sound.sh` and its desktop entry
- [x] 1.4 Makefile: drop `VIDEO` and `ALSADEV`

## 2. vncd

- [x] 2.1 Remove `/api/live.flv` and its ffmpeg FLV arguments
- [x] 2.2 Remove `videoAvailable` from the state
- [x] 2.3 Remove `ALSADEV`, `alsa_capture_device`, `.asoundrc` from the home skeleton and the `/dev/snd` group change
- [x] 2.4 Update tests

## 3. Web client

- [x] 3.1 `index.html`, `app.js`: remove video mode
- [x] 3.2 Remove `video.html` and `scripts/flv.min.js`

## 4. CI

- [x] 4.1 Build and smoke-test one image per base and flavor; drop the video variant
- [x] 4.2 Publish no `-video` tags; `<release>` and `latest` from `ubuntu-26.04-xfce4`

## 5. Docs

- [x] 5.1 README: tags without `-video`, `latest` on 26.04, Sound section replaced by video and sound through `labwc` / GNOME on 26.04, remove `ALSADEV`
- [x] 5.2 DEVELOPMENT.md and ARCHITECTURE.md

## 6. Verify

- [x] 6.1 `make test`, `make lint`, actionlint
- [x] 6.2 Build `xfce4` on `ubuntu:26.04`: no ffmpeg, client works, `/?video` shows VNC, `/api/live.flv` is 404
- [x] 6.3 `labwc` still streams video and sound over WebRTC
