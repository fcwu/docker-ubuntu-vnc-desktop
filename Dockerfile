# syntax=docker/dockerfile:1
#
# Build arguments:
#   BASE_IMAGE      ubuntu:24.04 (default), ubuntu:26.04, debian:13
#   FLAVOR          xfce4 (default), gnome (X11 on ubuntu:24.04 and debian:13,
#                   Wayland on ubuntu:26.04), labwc (Wayland, ubuntu:26.04 only)
#   VIDEO           true installs ffmpeg for video mode (?video) of the X11
#                   flavors; default false. The Wayland desktops always have
#                   ffmpeg.
#   NOVNC_VERSION   noVNC release tag without the leading "v"
#
# Multi-arch: docker buildx build --platform linux/amd64,linux/arm64 .

ARG BASE_IMAGE=ubuntu:24.04

################################################################################
# vncd: static musl binary, independent of the base image's glibc
################################################################################
FROM rust:1-alpine AS vncd
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY vncd/Cargo.toml vncd/Cargo.lock ./
COPY vncd/src ./src
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked \
    && cp target/release/vncd /vncd \
    && /vncd --version

################################################################################
# noVNC: upstream release plus the state hook for the wrapper page
################################################################################
FROM alpine:3 AS novnc
ARG NOVNC_VERSION=1.7.0
RUN apk add --no-cache curl \
    && mkdir /novnc \
    && curl -fsSL "https://github.com/novnc/noVNC/archive/refs/tags/v${NOVNC_VERSION}.tar.gz" \
       | tar -xz --strip-components=1 -C /novnc \
    && rm -rf /novnc/tests /novnc/utils /novnc/docs /novnc/snap /novnc/po /novnc/.github \
    && grep -q '</body>' /novnc/vnc.html \
    && sed -i 's#</body>#<script type="module" src="../vncd-hook.js"></script>\n</body>#' /novnc/vnc.html

################################################################################
# runtime image
################################################################################
FROM ${BASE_IMAGE}
ARG FLAVOR=xfce4
LABEL org.opencontainers.image.title="docker-ubuntu-vnc-desktop" \
      org.opencontainers.image.source="https://github.com/fcwu/docker-ubuntu-vnc-desktop" \
      org.opencontainers.image.licenses="Apache-2.0" \
      maintainer="fcwu.tw@gmail.com"

COPY docker/install-packages.sh /usr/local/sbin/install-packages.sh
RUN sh /usr/local/sbin/install-packages.sh "${FLAVOR}"

# Video mode. Declared after the desktop layer so VIDEO=true reuses it.
ARG VIDEO=false
RUN case "${VIDEO}" in \
      true) apt-get update \
            && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends ffmpeg \
            && apt-get clean && rm -rf /var/lib/apt/lists/* ;; \
      false) ;; \
      *) echo "VIDEO must be true or false, got '${VIDEO}'" >&2; exit 1 ;; \
    esac

COPY rootfs /
# Sound on Wayland goes through PipeWire; the ALSA loopback launcher of the
# X11 flavors would only show an error there.
RUN if [ "${FLAVOR}" = labwc ] || [ "$(cat /etc/vncd/desktop 2>/dev/null)" = gnome-wayland ]; then \
      rm /usr/share/applications/chromium-browser-sound.desktop /usr/local/bin/chromium-browser-sound.sh; \
    fi
COPY frontend /usr/local/lib/web/frontend
COPY --from=novnc /novnc /usr/local/lib/web/frontend/static/novnc
COPY --from=vncd /vncd /usr/local/bin/vncd

ENV VNCD_DESKTOP=${FLAVOR} \
    LANG=C.UTF-8 \
    HOME=/root \
    SHELL=/bin/bash
WORKDIR /root
EXPOSE 80 5900
HEALTHCHECK --interval=30s --timeout=5s --start-period=30s CMD ["/usr/local/bin/vncd", "healthcheck"]
STOPSIGNAL SIGTERM
ENTRYPOINT ["/usr/local/bin/vncd"]
