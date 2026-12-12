## ADDED Requirements

### Requirement: Chromium closes cleanly at shutdown
When `vncd` shuts down and the agent API is on, it SHALL send the DevTools command `Browser.close` to the Chromium listening on 127.0.0.1:9222 and wait until the DevTools port is closed and no Chromium browser process remains, for at most 5 seconds, before stopping the desktop programs. When nothing listens on the port it SHALL go on at once.

#### Scenario: Cookie survives a restart
- **WHEN** the container runs with its home directory on a volume, a site sets a cookie with `Max-Age=86400` in Chromium, and the container is stopped with `docker stop` and started again
- **THEN** Chromium sends that cookie to the site again

#### Scenario: No Chromium running
- **WHEN** the container stops and no Chromium runs
- **THEN** shutdown does not wait for Chromium
