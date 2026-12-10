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

## Release

Work lands on `main`. CI builds and smoke-tests every image on each push to `main` and on pull requests, without publishing. To release, tag a commit on `main` with the version and push the tag:

```shell
git tag -a 5.0.0 -m 5.0.0
git push origin 5.0.0
```

The tag run publishes `<version>-<base>-<flavor>[-video]` for every image, then `<version>` and `latest` for `ubuntu-24.04-xfce4` last, so the GHCR package page lists them first. A leading `v` in the tag (`v4.1.0`) is dropped from the image tags.

On the 1st of every month CI releases the next patch version from `main` (for example 5.0.0 → 5.0.1), so the images get the security updates of their base images. It publishes the images first, then creates the tag `v<version>` and its GitHub release. To run it now, start the `ci` workflow on `main` from the Actions tab or with `gh workflow run ci.yml --ref main`.
