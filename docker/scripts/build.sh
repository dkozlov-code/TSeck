#!/usr/bin/env bash
# Build the release binary inside Docker and export it to dist/<platform>/tseck.
set -euo pipefail

# shellcheck source=docker/scripts/common.sh
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/common.sh"

need_docker

version="$(default_version)"
platform="$(detect_platform)"
slug="$(platform_slug "$platform")"
dest="${ROOT_DIR}/dist/${slug}"

rm -rf "$dest"
mkdir -p "$dest"

dockerfile="$DOCKERFILE"
extra_args=()
if [[ -n "${TSCEK_BUILDER_IMAGE:-}" ]]; then
    TSCEK_BUILDER_IMAGE="$(printf '%s' "$TSCEK_BUILDER_IMAGE" | tr '[:upper:]' '[:lower:]')"
    if docker pull "$TSCEK_BUILDER_IMAGE" >/dev/null 2>&1; then
        printf 'Using prebuilt builder image %s\n' "$TSCEK_BUILDER_IMAGE"
        dockerfile="${ROOT_DIR}/docker/prebuilt.Dockerfile"
        extra_args+=(--build-arg "BUILDER_IMAGE=${TSCEK_BUILDER_IMAGE}")
        unset DOCKER_CACHE_FROM DOCKER_CACHE_TO
    else
        printf 'warning: prebuilt image %s is unavailable; using full Docker build\n' \
            "$TSCEK_BUILDER_IMAGE" >&2
    fi
fi

build_args=(
    --file "$dockerfile"
    --target export
    --platform "$platform"
    --build-arg "VERSION=${version}"
    --output "type=local,dest=${dest}"
    "${extra_args[@]}"
)
if [[ "$dockerfile" == "$DOCKERFILE" ]]; then
    build_args+=(--build-arg "RUST_VERSION=${RUST_VERSION}")
fi
buildx build "${build_args[@]}" "$ROOT_DIR"

[[ -f "${dest}/tseck" ]] || die "build finished without producing ${dest}/tseck"
[[ -f "${dest}/tseck.deb" ]] || die "build finished without producing ${dest}/tseck.deb"
chmod +x "${dest}/tseck"

printf 'Built TSeck %s for %s -> %s (binary + tseck.deb)\n' \
    "$version" "$platform" "${dest}"
