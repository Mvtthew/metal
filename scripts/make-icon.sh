#!/usr/bin/env bash
# Builds assets/Metal.icns from scripts/icon.swift. Needs macOS (swift, sips, iconutil).
# The .icns is committed; the iconset and the PNGs are temporary and are not.
#
# Usage: scripts/make-icon.sh
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

mkdir -p "$root/assets" "$work/Metal.iconset"
swift "$root/scripts/icon.swift" "$work/icon-1024.png"

# The sizes iconutil expects: 16, 32, 128, 256 and 512 points, each also at 2x.
for point in 16 32 128 256 512; do
  sips -z "$point" "$point" "$work/icon-1024.png" --out "$work/Metal.iconset/icon_${point}x${point}.png" >/dev/null
  double=$((point * 2))
  sips -z "$double" "$double" "$work/icon-1024.png" --out "$work/Metal.iconset/icon_${point}x${point}@2x.png" >/dev/null
done

iconutil -c icns "$work/Metal.iconset" -o "$root/assets/Metal.icns"
echo "Wrote $root/assets/Metal.icns"
