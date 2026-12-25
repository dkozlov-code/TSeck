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

buildx build \
    --file "$DOCKERFILE" \
    --target export \
    --platform "$platform" \
    --build-arg "RUST_VERSION=${RUST_VERSION}" \
    --build-arg "VERSION=${version}" \
    --output "type=local,dest=${dest}" \
    "$ROOT_DIR"

[[ -f "${dest}/tseck" ]] || die "build finished without producing ${dest}/tseck"
chmod +x "${dest}/tseck"

printf 'Built TSeck %s for %s -> %s\n' "$version" "$platform" "${dest}/tseck"
