## MODIFIED Requirements

### Requirement: State API
`GET /api/state` SHALL return `{"code":200,"data":{"id":N,"width":W,"height":H,"config":{"fixedResolution":bool,"sizeChangedCount":C,"webrtcAvailable":bool}}}`, where `webrtcAvailable` is true in the Wayland flavors (`labwc`, and `gnome` on `ubuntu:26.04`) when the WebRTC UDP socket is bound. `config` SHALL NOT carry `videoAvailable`. In the `labwc` flavor with `VNC_PASSWORD` set, `config` SHALL also carry `vncUsername`, the desktop user's name, which the web client sends with the password so the credentials dialog asks only for the password. When the query parameter `id` is greater than or equal to the current state id, the request SHALL wait up to 30 seconds for a state change (health, size or restart) before answering. The query parameter `video` SHALL be accepted and ignored.

#### Scenario: Long polling
- **WHEN** a client requests `/api/state?id=<current id>` and nothing changes
- **THEN** the response arrives after about 30 seconds with the same id

#### Scenario: Immediate answer for stale id
- **WHEN** a client requests `/api/state?id=-1`
- **THEN** the response arrives immediately

#### Scenario: WebRTC flag
- **WHEN** a client requests `/api/state?id=-1` from a `labwc` container or a `gnome` container on `ubuntu:26.04`
- **THEN** `config.webrtcAvailable` is `true` and `config` has no `videoAvailable`

#### Scenario: Password-only login on labwc
- **WHEN** a `labwc` container runs with `VNC_PASSWORD` and a browser opens the web client
- **THEN** the credentials dialog shows only the password field, and the password alone connects

## REMOVED Requirements

### Requirement: Video mode with sound
**Reason**: The `-video` images and their FLV stream are replaced by WebRTC video and sound in the Wayland flavors.
**Migration**: Use `ubuntu-26.04-labwc` or `ubuntu-26.04-gnome`; they stream the desktop with sound over WebRTC, publish `-p 8443:8443/udp` as the README describes. `/?video` shows the normal client and `/api/live.flv` returns 404.
