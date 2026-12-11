## Why

DeskDuet's main use is a desktop that a person and an AI agent share, yet the agent API is off until `AGENT_API=true` is set. Most users have to look up that variable before an agent can do anything.

## What Changes

- **BREAKING**: `AGENT_API` defaults to on. `/api/screenshot`, `/api/input`, `/api/windows`, `/api/mcp` and `/api/browser` are served, and Chromium opens its DevTools port on 127.0.0.1, unless `AGENT_API=false` is set.
- With no `WEB_PASSWORD` the start-up warning is now the agent one by default: anyone who reaches the port can control the desktop through the agent API.
- README: `AGENT_API` row shows default `true`, examples drop `-e AGENT_API=true`, and the Features list and Passwords section are shortened.

## Capabilities

### New Capabilities

### Modified Capabilities
- `web-gateway`: the agent endpoints and the Browser API are on unless `AGENT_API` is false.
- `desktop-runtime`: Chromium's DevTools port follows the new default.

## Impact

- `vncd/src/config.rs` default and tests; tests that rely on the old default.
- Users who ran without `AGENT_API` and without `WEB_PASSWORD` now expose the agent endpoints on the web port. The web client already gave the same reach to the desktop, so this adds no new control, only an easier one for scripts. Set `AGENT_API=false` to keep the old behaviour.
- README.md and README.zh-TW.md.
