#!/bin/sh
# Development launch only. All output stays under target/preview.
set -eu
cd "$(dirname "$0")/.."
if [ "$(uname -s)" != Darwin ]; then
    echo "This preview launcher requires macOS." >&2
    exit 1
fi
target="${CARGO_TARGET_DIR:-target}"
if [ "${1:-}" != "--no-build" ]; then
    cargo build --release --locked
fi
app="$target/preview/ApiKit.app"
mkdir -p "$app/Contents/MacOS"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>ApiKit</string>
    <key>CFBundleExecutable</key><string>ApiKit</string>
    <key>CFBundleIdentifier</key><string>dev.xjfyt.ApiKit</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleVersion</key><string>1</string>
    <key>CFBundleShortVersionString</key><string>0.1.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
cp "$target/release/apikit" "$app/Contents/MacOS/ApiKit.tmp"
mv "$app/Contents/MacOS/ApiKit.tmp" "$app/Contents/MacOS/ApiKit"
codesign --force --sign - "$app"
open "$app"
