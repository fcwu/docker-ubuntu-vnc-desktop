# Development

## Layout

| Path | Content |
|------|---------|
| `vncd/` | Rust crate: entrypoint, supervisor, web gateway |
| `frontend/` | Static web client served by `vncd` |
| `docker/install-packages.sh` | Package installation per distribution and flavor |
| `rootfs/` | Files copied into the image |
| `openspec/` | Specifications and change proposals |

## Test vncd

No local Rust toolchain is needed; the Makefile runs cargo in `rust:1-alpine`:

```
make test
make lint
```

With a local toolchain: `cd vncd && cargo test`.

## Build and run

```
make build BASE_IMAGE=ubuntu:24.04 FLAVOR=lxde
make gen-ssl   # optional, for SSL_PORT in `make run`
make run
make shell
```

## Change the frontend in a running container

The frontend has no build step. Copy changed files into a running container and reload the browser:

```
docker cp frontend/static/app.js ubuntu-desktop-lxde-test:/usr/local/lib/web/frontend/static/
```

## Change vncd in a running container

Build a static binary and replace it; the container restarts with the new one:

```
docker run --rm -v $PWD/vncd:/src -w /src rust:1-alpine sh -c 'apk add -q musl-dev && cargo build --release'
docker cp vncd/target/release/vncd ubuntu-desktop-lxde-test:/usr/local/bin/vncd
docker restart ubuntu-desktop-lxde-test
```

Set `VNCD_LOG=debug` for more log output.
