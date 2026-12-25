#!/usr/bin/env bash
# Build a native macOS application bundle: dist/TSeck.app
set -euo pipefail

# shellcheck source=docker/scripts/common.sh
source "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/common.sh"

[[ "$(uname -s)" == "Darwin" ]] || die "TSeck.app можно собрать только на macOS"
command -v cargo >/dev/null 2>&1 || die "cargo не найден: установите Rust (https://rustup.rs)"

version="$(default_version)"
app="${ROOT_DIR}/dist/TSeck.app"
target="${TSCEK_TARGET:-}"
export TSCEK_VERSION="$version"

if [[ -n "$target" ]]; then
    cargo build --release --locked --manifest-path "${ROOT_DIR}/Cargo.toml" --target "$target"
    binary="${ROOT_DIR}/target/${target}/release/tseck"
else
    cargo build --release --locked --manifest-path "${ROOT_DIR}/Cargo.toml"
    binary="${ROOT_DIR}/target/release/tseck"
fi

rm -rf "$app"
mkdir -p "${app}/Contents/MacOS" "${app}/Contents/Resources"
cp "$binary" "${app}/Contents/MacOS/TSeck"
chmod +x "${app}/Contents/MacOS/TSeck"

icon_entry=""
if [[ -f "${ROOT_DIR}/assets/macos/AppIcon.icns" ]]; then
    cp "${ROOT_DIR}/assets/macos/AppIcon.icns" "${app}/Contents/Resources/AppIcon.icns"
    icon_entry='    <key>CFBundleIconFile</key>
    <string>AppIcon</string>'
fi

cat > "${app}/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>ru</string>
    <key>CFBundleDisplayName</key>
    <string>TSeck</string>
    <key>CFBundleExecutable</key>
    <string>TSeck</string>
    <key>CFBundleIdentifier</key>
    <string>ru.tseck.app</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>TSeck</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${version}</string>
    <key>CFBundleVersion</key>
    <string>${version}</string>
${icon_entry}
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSPrincipalClass</key>
    <string>NSApplication</string>
    <key>NSHumanReadableCopyright</key>
    <string>TSeck · Apache-2.0</string>
</dict>
</plist>
EOF

# Ad-hoc signature lets the local bundle launch cleanly on Apple Silicon.
if command -v codesign >/dev/null 2>&1; then
    codesign --force --deep --sign - "$app" >/dev/null 2>&1 || true
fi

printf 'Built %s\n' "$app"
printf 'Run: open "%s"\n' "$app"
