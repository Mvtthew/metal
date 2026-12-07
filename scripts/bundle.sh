#!/usr/bin/env bash
# Builds metal-app and wraps it in target/Metal.app, signed ad hoc.
#
# macOS shows notifications only for a signed app bundle with a bundle identifier, so
# Metal needs this wrapper for Mac notifications. Without it (cargo run) none are posted.
#
# Usage: scripts/bundle.sh [--release]
#
# The bundle holds the binary and the icon. The binary still finds the sidecar and the built-in
# roles at the path the repository had when it was compiled (CARGO_MANIFEST_DIR, see
# crates/metal-app/src/sidecar.rs), so the bundle keeps working on this machine as long as
# this checkout stays where it is. METAL_SIDECAR and METAL_BUN still override.
set -euo pipefail

profile=debug
cargo_flags=()
for arg in "$@"; do
  case "$arg" in
    --release) profile=release; cargo_flags=(--release) ;;
    *) echo "usage: scripts/bundle.sh [--release]" >&2; exit 2 ;;
  esac
done

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
target="${CARGO_TARGET_DIR:-$root/target}"
app="$target/Metal.app"
# [workspace.package] version = "x.y.z"
version="$(awk -F'"' '/^version *=/ { print $2; exit }' "$root/Cargo.toml")"
version="${version:-0.0.0}"

cd "$root"
cargo build -p metal-app ${cargo_flags[@]+"${cargo_flags[@]}"}

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$target/$profile/metal-app" "$app/Contents/MacOS/Metal"
# Built by scripts/make-icon.sh and committed.
cp "$root/assets/Metal.icns" "$app/Contents/Resources/Metal.icns"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>dev.metal.Metal</string>
  <key>CFBundleName</key><string>Metal</string>
  <key>CFBundleDisplayName</key><string>Metal</string>
  <key>CFBundleExecutable</key><string>Metal</string>
  <key>CFBundleIconFile</key><string>Metal</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

# The notification centre refuses an unsigned bundle.
codesign --force --sign - "$app"

echo "Built $app ($profile, version $version)"
echo "Start it with: open $app --args <project folder>"
