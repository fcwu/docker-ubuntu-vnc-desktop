## Why

`vncd` still carries code for variables that were renamed or removed: `HTTP_PASSWORD` (renamed `WEB_PASSWORD` in 7.1.0), `SSL_PORT`/`SSL_CERT`/`SSL_KEY` (built-in HTTPS removed in v3) and `X11VNC_ARGS` (x11vnc replaced by Xvnc). Issue #352.

## What Changes

- **BREAKING**: `HTTP_PASSWORD` is no longer read as the web password. A container that sets only `HTTP_PASSWORD` stops at start with an error naming `WEB_PASSWORD`, so it never comes up without a password.
- The start-up warnings for `SSL_PORT` and `X11VNC_ARGS` and for `HTTP_PASSWORD` next to `WEB_PASSWORD` are removed; those variables are ignored.
- Specs say "the web password" instead of `HTTP_PASSWORD` where they mean the guard.

## Capabilities

### New Capabilities

### Modified Capabilities
- `web-gateway`: web password without the alias; the removed-HTTPS requirement goes away.
- `desktop-runtime`: `X11VNC_ARGS` is ignored silently.

## Impact

- `vncd/src/config.rs`, `vncd/src/main.rs`, tests in `web.rs` that use `HTTP_PASSWORD`.
- `ARCHITECTURE.md` mentions of `SSL_PORT` and `HTTP_PASSWORD`.
- Needs a major release (8.0); release notes list the removals under Upgrading.
