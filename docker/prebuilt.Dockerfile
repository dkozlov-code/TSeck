# syntax=docker/dockerfile:1.7
#
# Fast CI build on top of a prebuilt dependency image (docker/builder.Dockerfile).
# The builder image already has the Cargo registry and compiled dependencies
# under /src/target, so these stages only compile the TSeck crate/package.
ARG BUILDER_IMAGE

FROM ${BUILDER_IMAGE} AS base
WORKDIR /src

FROM base AS test

ARG TEST_NONCE=0

COPY Cargo.toml Cargo.lock build.rs ./
COPY assets ./assets
COPY src ./src
COPY tests ./tests

RUN echo "test run ${TEST_NONCE}" \
    && cargo fmt --all --check \
    && cargo clippy --locked --all-targets --offline -- -D warnings \
    && cargo test --locked --offline

FROM base AS build

ARG VERSION

ENV TSCEK_VERSION=${VERSION}

COPY Cargo.toml Cargo.lock build.rs ./
COPY assets ./assets
COPY src ./src
COPY docker/deb ./docker/deb

RUN set -eux; \
    cargo build --release --locked --offline --bin tseck; \
    mkdir -p /out /pkg/usr/bin /pkg/usr/share/applications \
        /pkg/usr/share/icons/hicolor/1024x1024/apps /pkg/DEBIAN; \
    cp target/release/tseck /out/tseck; \
    chmod 755 /out/tseck; \
    cp /out/tseck /pkg/usr/bin/tseck; \
    cp assets/macos/icon-1024.png /pkg/usr/share/icons/hicolor/1024x1024/apps/tseck.png; \
    cp docker/deb/tseck.desktop /pkg/usr/share/applications/tseck.desktop; \
    arch="$(dpkg --print-architecture)"; \
    sed -e "s/@VERSION@/${VERSION}/g" -e "s/@ARCH@/${arch}/g" \
        docker/deb/control.in > /pkg/DEBIAN/control; \
    chmod 644 /pkg/DEBIAN/control /pkg/usr/share/applications/tseck.desktop \
        /pkg/usr/share/icons/hicolor/1024x1024/apps/tseck.png; \
    dpkg-deb --root-owner-group --build /pkg /out/tseck.deb

FROM scratch AS export

COPY --from=build /out/tseck /tseck
COPY --from=build /out/tseck.deb /tseck.deb
