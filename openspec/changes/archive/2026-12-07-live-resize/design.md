## Context

`vncd` starts the X group (Xvfb, the desktop session, x11vnc) and `/api/reset?w=&h=` restarts the whole group at a new size. The prototype for issue #215 (notes and scripts kept on branch `prototype/live-resize`) compared:

| X server | desktop | resize from vncd (`xrandr`) | resize from the VNC client (`SetDesktopSize`) |
|---|---|---|---|
| Xvfb 21.1 | any | impossible | impossible |
| Xvnc 1.13 | xfce4 | works | works |
| Xvnc 1.13 | gnome | works with `--output --mode` and a retry; `--fb` in the same call made mutter turn the output off | works |
| Xorg dummy + x11vnc | xfce4 | works | x11vnc does not support it |
| Xorg dummy + x11vnc | gnome | mutter jumps back to the preferred mode | — |

## Goals / Non-Goals

**Goals:** a resize keeps the desktop session, its windows and the VNC connection, on both flavors. Keep `/api/reset`, `/resize` and the button as the ways to resize.

**Non-Goals:** following every browser window resize automatically; resizing from native VNC viewers (Xvnc runs with `AcceptSetDesktopSize=0`, so the size `vncd` reports stays the real one); a server-side switch to stop framebuffer updates in video mode.

## Decisions

1. **Xvnc instead of Xvfb + x11vnc.** One process, its memory matches Xvfb, it is packaged on Ubuntu 24.04/26.04 and Debian 13 (`tigervnc-standalone-server`), and it resizes on RANDR. Xorg dummy was rejected: more memory, still two processes, and it ignores the start size.
   Xvnc command: `Xvnc :1 -geometry WxH -depth 24 -nolisten tcp -rfbport 5900 -AlwaysShared -AcceptSetDesktopSize=0`, then `-SecurityTypes VncAuth -rfbauth <file>` with `VNC_PASSWORD` or `-SecurityTypes None` without it, then `XVNC_ARGS`.
2. **Server-side resize through `xrandr`.** `vncd` already runs on the display and `xrandr` is in every image. For WxH: read the output name and modes (`xrandr`), add a mode named `WxH` with a CVT-like modeline when it is missing (`--newmode`, `--addmode`), then `xrandr --output <out> --mode WxH`. No `--fb`: xrandr sizes the screen from the mode. Then wait 1.5 s and read the screen size again; if mutter put it back, set the mode again, up to 3 tries. The parsing and the argument lists are pure functions with unit tests; the commands run through `procs::output` with a timeout.
   Alternative: let noVNC send `SetDesktopSize` (`resizeSession`). It also worked on both flavors, but then the size changes without `vncd`, the API would lose its meaning and video mode would grab the wrong size.
3. **Fallback to a restart.** If `xrandr` fails or the size is still wrong after the retries, `vncd` logs a warning and restarts the X group at the new size, as before. A resize never ends at the wrong size.
4. **VNC password file in Rust.** The VNC password file is the first 8 bytes of the password, padded with zeros, DES-encrypted with the fixed VNC key. Both libvncserver and TigerVNC read it. Doing it in `vncd` (crate `des`) avoids depending on `vncpasswd`, whose name differs between packages. A unit test compares the output with a file written by `x11vnc -storepasswd`.
5. **`X11VNC_ARGS`.** Its options are x11vnc's and would stop Xvnc from starting, so it is ignored with a warning naming `XVNC_ARGS`.
6. **Video mode.** x11vnc's `-remote nofb` has no Xvnc equivalent. Video mode keeps receiving framebuffer updates; the noVNC canvas is hidden anyway. The `video` parameter of `/api/state` is accepted and ignored.
7. **Web client.** The first fit and the button call `api/reset?w=&h=` as before, but the client neither reloads the noVNC frame afterwards nor asks for confirmation: noVNC keeps its connection and receives the new size. The video stream is still restarted after a resize because ffmpeg grabs a fixed size.

## Risks / Trade-offs

- [mutter can still revert a size after the check] → the 1.5 s check with retries; the restart fallback when it keeps failing.
- [Windows outside a smaller screen] → Xfwm leaves them where they are; mutter moves them in. Same as on a real monitor change.
- [Users with `X11VNC_ARGS`] → warning at startup and a README note.
- [gnome-shell memory grows after the first resizes (330 MB → 595 MB after 200, then flat)] → measured as a one-time growth, not a leak.
