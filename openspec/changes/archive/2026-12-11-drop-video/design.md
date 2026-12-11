## Context

The X11 flavors (`xfce4`, and `gnome` on 24.04 and Debian) show the desktop through Xvnc only. Video mode added an FLV stream encoded by ffmpeg, which the `-video` images install, with sound from an ALSA loopback card. The Wayland flavors (`labwc`, `gnome` on 26.04) stream H.264 and Opus over WebRTC from PipeWire and always ship ffmpeg for it.

## Goals / Non-Goals

**Goals:** one image per base and flavor; video and sound come from the Wayland flavors; `latest` is Ubuntu 26.04 Xfce.

**Non-Goals:** no sound for the X11 flavors; no WebRTC for X11.

## Decisions

- **Remove the whole FLV path, not just the tags.** Without `-video` images no X11 image has ffmpeg, so `/api/live.flv`, `?video`, `video.html` and `flv.min.js` would be dead code. `/api/live.flv` goes away and returns 404 like any unknown path.
- **Remove `ALSADEV` and the ALSA loopback setup.** Its only consumer was the FLV stream and the Chromium launcher that played into `ALSADEV`. `alsa-utils` leaves the X11 package list; `.asoundrc` and the `/dev/snd` group change go too. PipeWire's ALSA plugin in the Wayland images is unrelated and stays.
- **Keep `config.ffmpeg`.** WebRTC finds ffmpeg on `PATH` and turns itself off without it.
- **`videoAvailable` leaves `/api/state`.** The only reader is the client's video mode. `?video` in the page URL is ignored.
- **`latest` and `<release>` = `ubuntu-26.04-xfce4`.** Xfce stays the default flavor; 26.04 is the current LTS.

## Risks / Trade-offs

- Users pulling `-video` tags stop getting updates. → README names the replacement; the old tags stay on GHCR.
- `latest` changes distro version under users. → Release note; `ubuntu-24.04-xfce4` stays published.
