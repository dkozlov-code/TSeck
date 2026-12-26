#!/usr/bin/env bash
# Shared helpers for the scripts in docker/scripts. Sourced, never executed.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
# shellcheck disable=SC2034 # used by the scripts that source this file
DOCKERFILE="${ROOT_DIR}/docker/Dockerfile"
RUST_VERSION="${RUST_VERSION:-1.100.1}"

die() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

need_docker() {
    command -v docker >/dev/null 2>&1 || die "Docker is required: https://docs.docker.com/get-docker/"
    docker info >/dev/null 2>&1 || die "Docker daemon is not running"
    docker buildx version >/dev/null 2>&1 || die "Docker Buildx is required (bundled with Docker Desktop)"
}

# Run Docker Buildx with optional remote cache settings. CI sets
# DOCKER_CACHE_FROM / DOCKER_CACHE_TO to type=gha,...; locally they are empty
# and BuildKit keeps its cache on the host.
buildx() {
    local command="${1:?buildx subcommand is required}"
    shift
    local progress="${BUILDKIT_PROGRESS:-auto}"
    if [[ -n "${DOCKER_CACHE_FROM:-}" && -n "${DOCKER_CACHE_TO:-}" ]]; then
        docker buildx "$command" --progress="$progress" \
            --cache-from "$DOCKER_CACHE_FROM" \
            --cache-to "$DOCKER_CACHE_TO" \
            "$@"
    elif [[ -n "${DOCKER_CACHE_FROM:-}" ]]; then
        docker buildx "$command" --progress="$progress" \
            --cache-from "$DOCKER_CACHE_FROM" \
            "$@"
    elif [[ -n "${DOCKER_CACHE_TO:-}" ]]; then
        docker buildx "$command" --progress="$progress" \
            --cache-to "$DOCKER_CACHE_TO" \
            "$@"
    else
        docker buildx "$command" --progress="$progress" "$@"
    fi
}

cargo_version() {
    sed -n 's/^version = "\([^"]*\)"/\1/p' "${ROOT_DIR}/Cargo.toml" | head -n 1
}

# Version baked into the binary. Priority:
#   1. explicit VERSION (release workflow passes the tag without "v")
#   2. `git describe` for local builds after the first tag
#   3. Cargo.toml (1.0.0 before the first tag)
default_version() {
    if [[ -n "${VERSION:-}" ]]; then
        printf '%s\n' "$VERSION"
        return
    fi

    if command -v git >/dev/null 2>&1 \
        && git -C "$ROOT_DIR" describe --tags >/dev/null 2>&1; then
        local described
        described="$(git -C "$ROOT_DIR" describe --tags --dirty 2>/dev/null)"
        printf '%s\n' "${described#v}"
        return
    fi

    cargo_version
}

# Docker platform for local images/artifacts. Defaults to the host architecture
# mapped to the Linux container platform (Docker Desktop on macOS/Windows runs
# Linux containers). Override with PLATFORM=linux/amd64 or linux/arm64.
detect_platform() {
    local requested="${PLATFORM:-}"
    if [[ -z "$requested" ]]; then
        case "$(uname -m)" in
            x86_64 | amd64) requested="linux/amd64" ;;
            arm64 | aarch64) requested="linux/arm64" ;;
            *) die "unsupported host architecture: $(uname -m); set PLATFORM=linux/amd64 or linux/arm64" ;;
        esac
    fi

    case "$requested" in
        linux/amd64 | linux-x86_64 | amd64 | x86_64) printf '%s\n' "linux/amd64" ;;
        linux/arm64 | linux-aarch64 | arm64 | aarch64) printf '%s\n' "linux/arm64" ;;
        *) die "unsupported PLATFORM '$requested' (expected linux/amd64 or linux/arm64)" ;;
    esac
}

platform_slug() {
    case "$1" in
        linux/amd64) printf '%s\n' "linux-x86_64" ;;
        linux/arm64) printf '%s\n' "linux-aarch64" ;;
        *) die "unsupported platform: $1" ;;
    esac
}
