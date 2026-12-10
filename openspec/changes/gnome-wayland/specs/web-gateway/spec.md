## MODIFIED Requirements

### Requirement: State API
`GET /api/state` SHALL return `{"code":200,"data":{"id":N,"width":W,"height":H,"config":{"fixedResolution":bool,"sizeChangedCount":C,"videoAvailable":bool,"webrtcAvailable":bool}}}`, where `videoAvailable` is true when `ffmpeg` was found on `PATH` at startup in an X11 flavor, and `webrtcAvailable` is true in the Wayland flavors (`labwc`, and `gnome` on `ubuntu:26.04`) when the WebRTC UDP socket is bound. In the `labwc` flavor with `VNC_PASSWORD` set, `config` SHALL also carry `vncUsername`, the desktop user's name, which the web client sends with the password so the credentials dialog asks only for the password. When the query parameter `id` is greater than or equal to the current state id, the request SHALL wait up to 30 seconds for a state change (health, size or restart) before answering. The query parameter `video` SHALL be accepted and ignored.

#### Scenario: Long polling
- **WHEN** a client requests `/api/state?id=<current id>` and nothing changes
- **THEN** the response arrives after about 30 seconds with the same id

#### Scenario: Immediate answer for stale id
- **WHEN** a client requests `/api/state?id=-1`
- **THEN** the response arrives immediately

#### Scenario: WebRTC flag
- **WHEN** a client requests `/api/state?id=-1` from a `labwc` container or a `gnome` container on `ubuntu:26.04`
- **THEN** `config.webrtcAvailable` is `true` and `config.videoAvailable` is `false`

#### Scenario: Password-only login on labwc
- **WHEN** a `labwc` container runs with `VNC_PASSWORD` and a browser opens the web client
- **THEN** the credentials dialog shows only the password field, and the password alone connects

### Requirement: Video mode with sound
`GET /api/live.flv` SHALL stream the screen as H.264 in FLV at 20 fps, with audio captured from the ALSA loopback device paired with `ALSADEV` (`hw:N,0` → `hw:N,1`, default `hw:2,1`) when `/dev/snd` exists. Opening the client with `?video` in the URL query or fragment SHALL play this stream instead of the VNC canvas while keyboard and mouse still go through VNC. The encoder SHALL stop when the client disconnects or stops reading the stream for 10 seconds. When ffmpeg is not installed, `/api/live.flv` SHALL return status 503 with a message naming the `VIDEO=true` build argument, and the client SHALL show the VNC view instead of the video. In the Wayland flavors, which install ffmpeg for WebRTC, `/api/live.flv` SHALL return status 503 with a message naming WebRTC.

#### Scenario: Video without a sound device
- **WHEN** `/api/live.flv` is requested on a container without `/dev/snd`
- **THEN** the response is a `video/x-flv` stream that contains video only

#### Scenario: Image without ffmpeg
- **WHEN** a browser opens `/?video` on an image built without `VIDEO=true`
- **THEN** the desktop is shown through VNC and `/api/live.flv` returns 503

#### Scenario: Encoder cleanup
- **WHEN** the browser tab playing the video is closed
- **THEN** no ffmpeg process remains 15 seconds later

#### Scenario: Video mode on Wayland
- **WHEN** `/api/live.flv` is requested in the `labwc` flavor or in `gnome` on `ubuntu:26.04`
- **THEN** the response is 503 and no ffmpeg is started

### Requirement: WebRTC streaming
In the Wayland flavors (`labwc`, and `gnome` on `ubuntu:26.04`) `vncd` SHALL stream the screen as H.264 and the `vncd` sink as Opus to browsers over WebRTC. All peers SHALL share one UDP port, `WEBRTC_PORT` (default 8443). The ICE candidate SHALL use `WEBRTC_HOST` when set, and otherwise the host of the signaling request, resolved when it is a name. Encoders SHALL run only while at least one peer is connected and SHALL stop within 10 seconds after the last peer leaves. A new peer SHALL receive a decodable picture within 3 seconds after the connection is up. When the screen size changes, peers SHALL receive the new size without reconnecting. When the UDP port cannot be bound, `vncd` SHALL log a warning and report `webrtcAvailable: false`, and the desktop SHALL keep working over VNC.

#### Scenario: Low-delay picture
- **WHEN** a browser on the same host opens the web client of a `labwc` container, or a `gnome` container on `ubuntu:26.04`, started with `-p 6080:80 -p 8443:8443/udp`
- **THEN** the page shows the desktop through WebRTC, and a window moved through VNC appears in its new place in the video within 300 ms

#### Scenario: Sound
- **WHEN** the user turns sound on in the web client and a desktop application plays a sound
- **THEN** the browser plays it

#### Scenario: Encoder cleanup
- **WHEN** the last browser tab with a WebRTC view is closed
- **THEN** no ffmpeg process remains 15 seconds later

#### Scenario: Port in use
- **WHEN** `WEBRTC_PORT` is already bound inside the container
- **THEN** the log says so, `/api/state` reports `webrtcAvailable: false` and VNC works
