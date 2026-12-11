## Why

The name `docker-ubuntu-vnc-desktop` describes the project of 2015. The images now include Debian and Wayland desktops with WebRTC, and the agent API lets a person and an AI agent work on one desktop. Issue #337 decided to rename the project to DeskDuet in 7.0.0.

## What Changes

- **BREAKING**: releases publish to `ghcr.io/fcwu/deskduet` with the same tag scheme. `ghcr.io/fcwu/docker-ubuntu-vnc-desktop` gets no new tags; its existing tags stay.
- CI names the image `ghcr.io/<owner>/deskduet`, independent of the GitHub repository name, so the rename of the repository can happen before or after this change lands.
- README and README.zh-TW: title DeskDuet, the tagline from #337, a description that leads with a person and an AI agent sharing one desktop, every `docker run` on the new image, and a note on the old name.
- Image labels, `Makefile` default image, the page title, `vncd` crate description, comments in `rootfs/`, the GNOME extension description and URL, and the reverse proxy help URL use the new name.
- Unchanged: `vncd`, environment variables, ports, the HTTP API and MCP endpoint, the GNOME extension UUID `vncd@fcwu.github.io`, the Docker Hub image `dorowu/ubuntu-desktop-lxde-vnc` and the `archive/master` tag.
- Done outside the repository by the owner: rename the GitHub repository to `fcwu/deskduet` and set its topics (`ai-agent`, `mcp`, `computer-use`, `vnc`, `webrtc`).

## Capabilities

### New Capabilities

### Modified Capabilities
- `image-build`: published image name changes to `ghcr.io/fcwu/deskduet`; the old package gets no new tags.

## Impact

- `.github/workflows/ci.yml`, `Dockerfile`, `Makefile`, `README.md`, `README.zh-TW.md`, `DEVELOPMENT.md`, `frontend/index.html`, `vncd/Cargo.toml`, `vncd/src/config.rs`, `vncd/src/main.rs`, `rootfs/`.
- Users pulling `ghcr.io/fcwu/docker-ubuntu-vnc-desktop` stay on 6.x until they switch the image name.
