#!/usr/bin/env bash
# Check formatting, run clippy and execute the test suite in Docker.
set -euo pipefail

# shellcheck source=docker/scripts/common.sh
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/common.sh"

need_docker

platform="$(detect_platform)"
slug="$(platform_slug "$platform")"

dockerfile="$DOCKERFILE"
extra_args=()
if [[ -n "${TSCEK_BUILDER_IMAGE:-}" ]]; then
    TSCEK_BUILDER_IMAGE="$(printf '%s' "$TSCEK_BUILDER_IMAGE" | tr '[:upper:]' '[:lower:]')"
    if docker pull "$TSCEK_BUILDER_IMAGE" >/dev/null 2>&1; then
        printf 'Using prebuilt builder image %s\n' "$TSCEK_BUILDER_IMAGE"
        dockerfile="${ROOT_DIR}/docker/prebuilt.Dockerfile"
        extra_args+=(--build-arg "BUILDER_IMAGE=${TSCEK_BUILDER_IMAGE}")
        # The prebuilt image already carries compiled dependencies; remote
        # BuildKit cache is not needed for this fast path.
        unset DOCKER_CACHE_FROM DOCKER_CACHE_TO
    else
        printf 'warning: prebuilt image %s is unavailable; using full Docker build\n' \
            "$TSCEK_BUILDER_IMAGE" >&2
    fi
fi

# A fresh nonce invalidates the test RUN layer, so fmt/clippy/tests always
# execute even though Cargo dependencies stay cached in the prebuilt image or
# BuildKit cache mounts.
build_args=(
    --file "$dockerfile"
    --target test
    --platform "$platform"
    --build-arg "TEST_NONCE=$(date +%s)"
    "${extra_args[@]}"
)
if [[ "$dockerfile" == "$DOCKERFILE" ]]; then
    build_args+=(--build-arg "RUST_VERSION=${RUST_VERSION}")
fi
buildx build "${build_args[@]}" "$ROOT_DIR"

printf 'Tests passed for %s\n' "$slug"
