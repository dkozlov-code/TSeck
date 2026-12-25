# syntax=docker/dockerfile:1.7
#
# Prebuilt dependency image for fast CI builds. It contains the Rust
# toolchain, Linux build/runtime libraries and compiled Cargo dependencies
# (release or test profile), so downstream Docker builds only recompile the
# TSeck crate itself. Published to GHCR by .github/workflows/base-images.yml.
ARG RUST_VERSION=1.100.1
FROM rust:${RUST_VERSION}-slim-bookworm

ARG PROFILE=release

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

COPY Cargo.toml Cargo.lock build.rs ./
COPY assets ./assets

# Build all dependencies against stub sources; real sources overwrite the
# stubs later and reuse the compiled target directory from this image.
RUN set -eux; \
    mkdir -p src tests; \
    printf 'fn main() {}\n' > src/main.rs; \
    printf '' > src/lib.rs; \
    cargo fetch --locked --target "$(rustc -vV | sed -n 's/^host: //p')"; \
    if [ "$PROFILE" = "release" ]; then \
        cargo build --release --locked --bin tseck; \
    else \
        cargo test --no-run --locked; \
    fi; \
    rm -rf src tests
