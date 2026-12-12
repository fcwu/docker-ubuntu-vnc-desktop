## Why

Agents log in to a site once and expect the session to last. With the home directory on a volume, a cookie set in Chromium was still gone after `docker stop` and `docker start`: Chromium started by the Browser API is not under the supervisor, so it is killed with SIGKILL when `vncd` exits and never writes its cookie database. Issue #354.

## What Changes

- When the container stops and the agent API is on, `vncd` sends DevTools `Browser.close` to Chromium and waits up to 5 seconds for it to quit before stopping the desktop.
- README: how to keep the browser profile with a home-directory volume.

## Capabilities

### New Capabilities

### Modified Capabilities
- `desktop-runtime`: Chromium is closed cleanly at shutdown.

## Impact

- `vncd/src/browser.rs` (`close`), `vncd/src/main.rs` shutdown.
- Shutdown takes up to 5 seconds longer when Chromium does not quit; Docker's default stop timeout is 10 seconds.
- With `AGENT_API=false` there is no DevTools port and nothing changes.
