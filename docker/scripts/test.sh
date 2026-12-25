#!/usr/bin/env bash
# Check formatting, run clippy and execute the test suite in Docker.
set -euo pipefail

# shellcheck source=docker/scripts/common.sh
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/common.sh"

need_docker

platform="$(detect_platform)"
slug="$(platform_slug "$platform")"

# A fresh nonce invalidates the test RUN layer, so fmt/clippy/tests always
# execute even though Cargo dependencies stay cached in BuildKit cache mounts.
buildx build \
    --file "$DOCKERFILE" \
    --target test \
    --platform "$platform" \
    --build-arg "RUST_VERSION=${RUST_VERSION}" \
    --build-arg "TEST_NONCE=$(date +%s)" \
    "$ROOT_DIR"

printf 'Tests passed for %s\n' "$slug"
