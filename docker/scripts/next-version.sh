#!/usr/bin/env bash
# Print the next SemVer version for a release, without the leading "v".
#
#   next-version.sh [patch|minor|major]   (default: patch, or $BUMP)
#
# Rules:
#   * no v* tags yet        -> 0.0.1 (first release is always v0.0.1)
#   * HEAD already tagged   -> reuse that tag (idempotent workflow re-runs)
#   * otherwise             -> bump the latest v* tag, default patch
set -euo pipefail

bump="${1:-${BUMP:-patch}}"

current="$(git tag --points-at HEAD --list 'v[0-9]*' --sort=-v:refname | head -n 1)"
if [[ -n "$current" ]]; then
    printf '%s\n' "${current#v}"
    exit 0
fi

latest="$(git tag --list 'v[0-9]*' --sort=-v:refname | head -n 1)"
if [[ -z "$latest" ]]; then
    printf '0.0.1\n'
    exit 0
fi

version="${latest#v}"
core="${version%%-*}"
IFS='.' read -r major minor patch <<<"$core"

if [[ ! "${major:-}" =~ ^[0-9]+$ || ! "${minor:-}" =~ ^[0-9]+$ || ! "${patch:-}" =~ ^[0-9]+$ ]]; then
    printf 'error: latest tag %s is not a vMAJOR.MINOR.PATCH version\n' "$latest" >&2
    exit 1
fi

case "$bump" in
    patch) patch=$((patch + 1)) ;;
    minor)
        minor=$((minor + 1))
        patch=0
        ;;
    major)
        major=$((major + 1))
        minor=0
        patch=0
        ;;
    *)
        printf 'error: unknown bump type %s (expected patch, minor or major)\n' "$bump" >&2
        exit 2
        ;;
esac

printf '%s.%s.%s\n' "$major" "$minor" "$patch"
