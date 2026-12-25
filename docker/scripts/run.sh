#!/usr/bin/env bash
# Build the runtime image and launch TSeck inside Docker.
#
#   make run                 -> open the GPUI window (forwards Wayland/X11)
#   make run ARGS="--version" -> CLI smoke run, no display needed
set -euo pipefail

# shellcheck source=docker/scripts/common.sh
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/common.sh"

need_docker

version="$(default_version)"
platform="$(detect_platform)"
image="tseck-run:local"

buildx build \
    --file "$DOCKERFILE" \
    --target runtime \
    --platform "$platform" \
    --build-arg "RUST_VERSION=${RUST_VERSION}" \
    --build-arg "VERSION=${version}" \
    --load \
    --tag "$image" \
    "$ROOT_DIR"

# Any explicit arguments use the CLI path and do not require a display.
if [[ $# -gt 0 ]]; then
    exec docker run --rm "$image" "$@"
fi

run_args=(--rm)
if [[ -t 0 && -t 1 ]]; then
    run_args+=(-i -t)
fi

host_os="$(uname -s)"
display_configured=0
xauth_mount=""

cleanup() {
    if [[ -n "$xauth_mount" ]]; then
        rm -f "$xauth_mount"
    fi
}
trap cleanup EXIT

# Prefer Wayland when a socket is reachable; otherwise fall back to X11.
if [[ -n "${WAYLAND_DISPLAY:-}" ]]; then
    wayland_path="$WAYLAND_DISPLAY"
    if [[ "$wayland_path" != /* ]]; then
        wayland_path="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/${WAYLAND_DISPLAY}"
    fi
    if [[ -S "$wayland_path" ]]; then
        run_args+=(
            --user "$(id -u):$(id -g)"
            -v "${wayland_path}:/tmp/wayland-0"
            -e XDG_RUNTIME_DIR=/tmp
            -e WAYLAND_DISPLAY=wayland-0
        )
        display_configured=1
    fi
fi

if [[ "$display_configured" -eq 0 && -n "${DISPLAY:-}" ]]; then
    case "$host_os" in
        Darwin | MINGW* | MSYS* | CYGWIN*)
            # XQuartz / VcXsrv listen on TCP. Allow network clients in XQuartz
            # (Preferences -> Security -> Allow connections from network clients).
            # macOS launchd sets DISPLAY to a socket path ending in ":0", so
            # keep only the display number after the last colon.
            display="host.docker.internal:${DISPLAY##*:}"
            run_args+=(
                --add-host host.docker.internal:host-gateway
                -e "DISPLAY=${display}"
            )
            display_configured=1
            ;;
        *)
            display_number="${DISPLAY#:}"
            display_number="${display_number%%.*}"
            if [[ -S "/tmp/.X11-unix/X${display_number}" ]]; then
                run_args+=(
                    --user "$(id -u):$(id -g)"
                    -v /tmp/.X11-unix:/tmp/.X11-unix:ro
                    -e "DISPLAY=${DISPLAY}"
                )
                xauth_source="${XAUTHORITY:-${HOME}/.Xauthority}"
                if [[ -f "$xauth_source" ]]; then
                    # The container runs with the host UID, so the cookie stays readable.
                    run_args+=(
                        -v "${xauth_source}:/tmp/.docker.xauthority:ro"
                        -e XAUTHORITY=/tmp/.docker.xauthority
                    )
                fi
                display_configured=1
            fi
            ;;
    esac
fi

if [[ "$display_configured" -eq 0 && -z "${TSCEK_ALLOW_HEADLESS:-}" ]]; then
    cat >&2 <<'EOF'
error: no graphical display found for the container.

TSeck is a desktop app. To open its window from Docker you need:
  • Linux / WSL2: an X11 (DISPLAY) or Wayland (WAYLAND_DISPLAY) session;
  • macOS: XQuartz with "Allow connections from network clients" enabled;
  • Windows: run from WSL2 (WSLg) or use an X server.

CLI checks need no display:  make run ARGS="--version"
EOF
    exit 1
fi

# Pass through a directly attached GPU when the host exposes one; otherwise
# Mesa's software Vulkan driver (lavapipe) inside the image is used.
if [[ -d /dev/dri ]]; then
    run_args+=(--device /dev/dri)
fi

docker run "${run_args[@]}" "$image"
