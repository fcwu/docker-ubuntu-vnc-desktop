.PHONY: build buildx run shell test lint gen-ssl clean

REPO       ?= ghcr.io/fcwu/docker-ubuntu-vnc-desktop
TAG        ?= latest
# ubuntu:24.04, ubuntu:26.04, debian:12, debian:13
BASE_IMAGE ?= ubuntu:24.04
# lxde, lxqt, xfce4
FLAVOR     ?= lxde
# true installs ffmpeg for video mode
VIDEO      ?= false
PLATFORMS  ?= linux/amd64,linux/arm64
NAME       ?= ubuntu-desktop-lxde-test

RUST_IMAGE ?= rust:1-alpine
CARGO = docker run --rm -v $(CURDIR)/vncd:/src -v vncd-cargo:/usr/local/cargo/registry \
	-v vncd-target:/src/target -w /src $(RUST_IMAGE) sh -c

# Build the image for the local platform
build:
	docker build --build-arg BASE_IMAGE=$(BASE_IMAGE) --build-arg FLAVOR=$(FLAVOR) \
		--build-arg VIDEO=$(VIDEO) -t $(REPO):$(TAG) .

# Build and push a multi-arch image
buildx:
	docker buildx build --platform $(PLATFORMS) --build-arg BASE_IMAGE=$(BASE_IMAGE) \
		--build-arg FLAVOR=$(FLAVOR) --build-arg VIDEO=$(VIDEO) -t $(REPO):$(TAG) --push .

# Test run the container; the local dir is mounted under /src read-only
run:
	docker run --rm \
		-p 6080:80 -p 6081:443 \
		-v $(CURDIR):/src:ro \
		-e USER=doro -e PASSWORD=mypassword \
		-e ALSADEV=hw:2,0 \
		-e SSL_PORT=443 \
		-e RELATIVE_URL_ROOT=approot \
		-e OPENBOX_ARGS="--startup /usr/bin/galculator" \
		-v $(CURDIR)/ssl:/etc/nginx/ssl \
		--shm-size 1g \
		--name $(NAME) \
		$(REPO):$(TAG)

# Connect inside the running container for debugging
shell:
	docker exec -it $(NAME) bash

# Unit and integration tests of vncd (runs in a Rust container)
test:
	$(CARGO) 'apk add -q musl-dev && cargo test'

lint:
	$(CARGO) 'apk add -q musl-dev && rustup component add clippy rustfmt >/dev/null && cargo fmt --check && cargo clippy --all-targets -- -D warnings'

# Generate a self-signed certificate for HTTPS
gen-ssl:
	mkdir -p ssl
	openssl req -x509 -nodes -days 365 -newkey rsa:2048 \
		-subj "/CN=localhost" -keyout ssl/nginx.key -out ssl/nginx.crt

clean:
	docker rmi $(REPO):$(TAG)
	docker image prune -f
