# syntax=docker/dockerfile:1.7
#
# One Dockerfile for every local workflow. Stages:
#   dev      interactive shell with toolchain + downloaded crates
#   test     rustfmt + clippy + unit tests (run during the build)
#   build    release binary built with BuildKit caches
#   deb      binary + desktop entry + icon packaged as tseck.deb
#   export   scratch stage exporting tseck and tseck.deb for `make build`
#   runtime  minimal Linux image used by `make run`

ARG RUST_VERSION=1.100.1
ARG VERSION=0.0.1

# ---------------------------------------------------------------------------
# Base: pinned Rust toolchain + native dependencies required by GPUI on Linux.
# ---------------------------------------------------------------------------
FROM rust:${RUST_VERSION}-slim-bookworm AS base

ENV DEBIAN_FRONTEND=noninteractive \
    CARGO_INCREMENTAL=0 \
    CARGO_BUILD_JOBS=2 \
    CARGO_TERM_COLOR=always \
    RUSTFLAGS="-C link-arg=-fuse-ld=lld"

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        build-essential \
        ca-certificates \
        dpkg \
        pkg-config \
        libfontconfig-dev \
        libssl-dev \
        libwayland-dev \
        libx11-dev \
        libxcb1-dev \
        libxcb-xkb-dev \
        libxkbcommon-dev \
        libxkbcommon-x11-dev \
        libvulkan1 \
        lld \
    && rm -rf /var/lib/apt/lists/* \
    && rustup component add rustfmt clippy

WORKDIR /src

# ---------------------------------------------------------------------------
# Dev shell: `make shell` bind-mounts the checkout over /src.
# ---------------------------------------------------------------------------
FROM base AS dev

COPY Cargo.toml Cargo.lock build.rs ./
COPY assets ./assets
COPY src ./src
COPY tests ./tests

# Bake the crates for the container's target into the image so the shell can
# build offline after `make shell` mounts the checkout over /src. The download
# goes through the same BuildKit cache as `make test`/`make build`, so the
# crates are fetched from the network only once.
#
# `make shell` runs as the host UID so files it creates stay editable on the
# host (important on Linux). Cargo needs a writable registry cache, and a new
# named volume inherits the ownership/mode of the directory it is mounted on.
RUN --mount=type=cache,id=tseck-cargo-registry,target=/cargo-home/registry \
    CARGO_HOME=/cargo-home \
    cargo fetch --locked --target "$(rustc -vV | sed -n 's/^host: //p')" \
    && mkdir -p /usr/local/cargo/registry \
    && cp -a /cargo-home/registry/. /usr/local/cargo/registry/ \
    && chmod -R a+rwX /usr/local/cargo \
    && mkdir -p /cargo-target \
    && chmod 1777 /cargo-target

ENV CARGO_TARGET_DIR=/cargo-target \
    HOME=/tmp
CMD ["bash"]

# ---------------------------------------------------------------------------
# Test stage: fmt + clippy + tests run during the build. `make test` passes a
# fresh TEST_NONCE so BuildKit never reuses a previous test result, while the
# Cargo registry and target directory live in cache mounts and survive edits.
# ---------------------------------------------------------------------------
FROM base AS test

ARG TEST_NONCE=0
ARG TARGETARCH

COPY Cargo.toml Cargo.lock build.rs ./
COPY assets ./assets
COPY src ./src

RUN --mount=type=cache,id=tseck-cargo-registry,target=/usr/local/cargo/registry \
    cargo fetch --locked --target "$(rustc -vV | sed -n 's/^host: //p')"

COPY tests ./tests

RUN --mount=type=cache,id=tseck-cargo-registry,target=/usr/local/cargo/registry \
    --mount=type=cache,id=tseck-test-target-${TARGETARCH},target=/src/target \
    echo "test run ${TEST_NONCE}" \
    && cargo fmt --all --check \
    && cargo clippy --locked --all-targets --offline -- -D warnings \
    && cargo test --locked --offline

# ---------------------------------------------------------------------------
# Release build. Registry and target directories are BuildKit cache mounts so
# dependency compilation survives source changes on every host platform.
# ---------------------------------------------------------------------------
FROM base AS build

ARG VERSION
ARG TARGETARCH

ENV TSCEK_VERSION=${VERSION}

COPY Cargo.toml Cargo.lock build.rs ./
COPY assets ./assets
COPY src ./src

RUN --mount=type=cache,id=tseck-cargo-registry,target=/usr/local/cargo/registry \
    --mount=type=cache,id=tseck-target-${TARGETARCH},target=/src/target \
    cargo build --release --locked --bin tseck \
    && mkdir -p /out \
    && cp target/release/tseck /out/tseck

# ---------------------------------------------------------------------------
# Ubuntu/Debian package: binary + desktop entry + icon -> tseck.deb.
# ---------------------------------------------------------------------------
FROM base AS deb

ARG VERSION

COPY --from=build /out/tseck /pkg/usr/bin/tseck
COPY assets/macos/icon-1024.png /pkg/usr/share/icons/hicolor/1024x1024/apps/tseck.png
COPY docker/deb/tseck.desktop /pkg/usr/share/applications/tseck.desktop
COPY docker/deb/control.in /tmp/control.in

RUN set -eux; \
    chmod 755 /pkg/usr/bin/tseck; \
    mkdir -p /pkg/DEBIAN /out; \
    arch="$(dpkg --print-architecture)"; \
    sed -e "s/@VERSION@/${VERSION}/g" -e "s/@ARCH@/${arch}/g" \
        /tmp/control.in > /pkg/DEBIAN/control; \
    chmod 644 /pkg/DEBIAN/control /pkg/usr/share/applications/tseck.desktop \
        /pkg/usr/share/icons/hicolor/1024x1024/apps/tseck.png; \
    dpkg-deb --root-owner-group --build /pkg /out/tseck.deb

# ---------------------------------------------------------------------------
# Local exporter: `docker buildx build --target export --output type=local`.
# ---------------------------------------------------------------------------
FROM scratch AS export

COPY --from=build /out/tseck /tseck
COPY --from=deb /out/tseck.deb /tseck.deb

# ---------------------------------------------------------------------------
# Runtime image for `make run`: display/Vulkan libraries + fonts for the UI.
# ---------------------------------------------------------------------------
FROM debian:bookworm-slim AS runtime

ARG VERSION

LABEL org.opencontainers.image.title="TSeck" \
      org.opencontainers.image.description="TSeck — локальный аудитор технических заданий" \
      org.opencontainers.image.version="${VERSION}" \
      org.opencontainers.image.licenses="Apache-2.0"

ENV LANG=C.UTF-8 \
    HOME=/home/tseck

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates \
        fonts-dejavu-core \
        libegl1 \
        libfontconfig1 \
        libgl1 \
        libssl3 \
        libvulkan1 \
        libwayland-client0 \
        libx11-6 \
        libxcb1 \
        libxkbcommon-x11-0 \
        libxkbcommon0 \
        mesa-vulkan-drivers \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --create-home --home-dir /home/tseck --shell /usr/sbin/nologin tseck

COPY --from=build /out/tseck /usr/local/bin/tseck

USER tseck
WORKDIR /home/tseck

ENTRYPOINT ["/usr/local/bin/tseck"]
