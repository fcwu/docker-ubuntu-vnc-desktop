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

| Build argument | Default | Values |
|---|---|---|
| `BASE_IMAGE` | `ubuntu:24.04` | `ubuntu:24.04`, `ubuntu:26.04`, `debian:13` |
| `FLAVOR` | `xfce4` | `xfce4`, `gnome` (not on `ubuntu:26.04`) |
| `VIDEO` | `false` | `true` installs ffmpeg for video mode |

```
make build BASE_IMAGE=debian:13 FLAVOR=xfce4 VIDEO=true
make run
make shell
```

or with Docker directly:

```
docker build --build-arg BASE_IMAGE=debian:13 --build-arg FLAVOR=gnome -t desktop .
docker buildx build --platform linux/amd64,linux/arm64 -t <repo>:<tag> --push .
```

## Change the frontend in a running container

The frontend has no build step. Copy changed files into a running container and reload the browser:

```
docker cp frontend/static/app.js ubuntu-desktop-test:/usr/local/lib/web/frontend/static/
```

## Change vncd in a running container

Build a static binary and replace it; the container restarts with the new one:

```
docker run --rm -v $PWD/vncd:/src -w /src rust:1-alpine sh -c 'apk add -q musl-dev && cargo build --release'
docker cp vncd/target/release/vncd ubuntu-desktop-test:/usr/local/bin/vncd
docker restart ubuntu-desktop-test
```

Set `VNCD_LOG=debug` for more log output.
