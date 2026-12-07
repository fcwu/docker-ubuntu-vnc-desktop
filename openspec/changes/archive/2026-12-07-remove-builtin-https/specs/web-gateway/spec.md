## REMOVED Requirements

### Requirement: HTTPS
**Reason**: BREAKING. TLS is terminated by a reverse proxy in front of the container (Caddy, nginx, Traefik, Cloudflare Tunnel), which handles certificates, renewal and modern protocols better than a built-in listener. Removing it drops `rustls` and `axum-server` from `vncd`.
**Migration**: Remove `SSL_PORT`, `SSL_CERT`, `SSL_KEY` and the `/etc/nginx/ssl` mount. Publish `HTTP_PORT` to a reverse proxy that terminates TLS and forwards WebSocket upgrades, as described in the README section "Running behind a reverse proxy".

## ADDED Requirements

### Requirement: Removed HTTPS settings
The gateway SHALL serve only plain HTTP and SHALL NOT listen on `SSL_PORT`. When `SSL_PORT` is set to any non-empty value, `vncd` SHALL log a warning at startup that built-in HTTPS was removed, that `SSL_PORT`, `SSL_CERT` and `SSL_KEY` are ignored, and that TLS belongs in a reverse proxy, with a link to the README section "Running behind a reverse proxy"; it SHALL then start normally and serve plain HTTP on `HTTP_PORT`. The value of `SSL_PORT` SHALL NOT be parsed, so an invalid value does not stop startup.

#### Scenario: Upgraded container still sets SSL_PORT
- **WHEN** the container starts with `SSL_PORT=443` and a certificate mounted at `/etc/nginx/ssl`
- **THEN** the log contains a warning that names `SSL_PORT` and the reverse-proxy README section, nothing listens on 443, and `http://host:<published HTTP port>/` serves the client

#### Scenario: No warning by default
- **WHEN** the container starts without `SSL_PORT`
- **THEN** no warning about HTTPS is logged

### Requirement: Reverse proxy
The gateway SHALL work behind a reverse proxy that terminates TLS and forwards requests, including WebSocket upgrades, to `HTTP_PORT` over plain HTTP. The web client SHALL derive the WebSocket scheme, host, port and path from the page URL, so that a page loaded over `https://` connects to `wss://` on the same origin. Together with `RELATIVE_URL_ROOT`, the gateway SHALL work when the proxy forwards a sub-path unchanged.

#### Scenario: Caddy with an internal certificate
- **WHEN** Caddy with `tls internal` proxies `https://localhost:8443/` to the container's HTTP port and Chrome opens that URL
- **THEN** the desktop is shown, noVNC connects over `wss://localhost:8443/websockify`, and the clipboard syncs both ways

#### Scenario: Sub-path behind a proxy
- **WHEN** a proxy forwards `https://example.test/desk/` unchanged to a container started with `RELATIVE_URL_ROOT=desk`
- **THEN** the desktop is shown and the WebSocket connects to `wss://example.test/desk/websockify`

## MODIFIED Requirements

### Requirement: HTTP basic authentication
When `HTTP_PASSWORD` is set, every request on the public HTTP ports, including WebSocket upgrades, SHALL require HTTP basic authentication with user name `USER` (default `root`) and that password, and SHALL answer 401 with a `WWW-Authenticate: Basic` header otherwise.

#### Scenario: Missing credentials
- **WHEN** `HTTP_PASSWORD=pw` is set and a request has no `Authorization` header
- **THEN** the response status is 401

#### Scenario: Valid credentials
- **WHEN** the request carries basic credentials `root:pw`
- **THEN** the page is served
