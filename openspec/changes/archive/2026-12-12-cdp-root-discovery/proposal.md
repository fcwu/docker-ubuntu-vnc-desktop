## Why

The agent-browser CLI cannot use the Browser API. It drops the path, query and user info of an HTTP `--cdp` URL and asks for `/json/version` and `/devtools/browser` at the root, and it cannot send headers, so with `WEB_PASSWORD` set it gets 401 on every path. Only a `ws://` URL keeps its query string. Issue #353.

## What Changes

- With the agent API on, `/json`, `/json/*` and `/devtools/*` at the root are served exactly like the same paths under `/api/browser/`: same proxy, password, cross-site check and session end. `--cdp http://localhost:6080` then works.
- The Browser API paths, under `/api/browser` and at the root, accept the web password as a `token` query parameter, which is removed before the request reaches Chromium. No other path takes it.
- README: the Browser API section compares Playwright MCP, the agent-browser CLI and plain CDP, with an example of each.

## Capabilities

### New Capabilities

### Modified Capabilities
- `web-gateway`: CDP discovery and DevTools WebSockets also at the root.

## Impact

- `vncd/src/web.rs` routes. The web client serves only `index.html` and `static/`, so the new paths do not shadow it.
- A password in a URL ends up in shell history and process lists; the README says to prefer the header.
