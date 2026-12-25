#!/usr/bin/env bash
# Open an interactive shell in the dev container with the checkout mounted.
set -euo pipefail

# shellcheck source=docker/scripts/common.sh
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/common.sh"

need_docker

image="tseck-dev:local"

buildx build \
    --file "$DOCKERFILE" \
    --target dev \
    --build-arg "RUST_VERSION=${RUST_VERSION}" \
    --load \
    --tag "$image" \
    "$ROOT_DIR"

# Match the host UID/GID so files created in /src stay owned by the developer
# (this matters on Linux). The dev image makes CARGO_HOME and /cargo-target
# writable for any UID, and the git safe.directory entry covers bind mounts
# whose ownership Docker Desktop does not map (e.g. Windows drives).
exec docker run --rm -it \
    --user "$(id -u):$(id -g)" \
    -e GIT_CONFIG_COUNT=1 \
    -e GIT_CONFIG_KEY_0=safe.directory \
    -e GIT_CONFIG_VALUE_0=/src \
    -v "${ROOT_DIR}:/src" \
    -v "tseck-cargo-target:/cargo-target" \
    -w /src \
    "$image" bash
