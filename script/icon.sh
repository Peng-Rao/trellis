#!/usr/bin/env bash
# Renders assets/icon.svg into assets/AppIcon.icns. Needs rsvg-convert
# (brew install librsvg); the .icns is committed, so building does not.
set -euo pipefail
cd "$(dirname "$0")/.."
set_dir=$(mktemp -d)/AppIcon.iconset
mkdir -p "$set_dir"
for size in 16 32 128 256 512; do
  rsvg-convert -w $size -h $size assets/icon.svg -o "$set_dir/icon_${size}x${size}.png"
  rsvg-convert -w $((size * 2)) -h $((size * 2)) assets/icon.svg -o "$set_dir/icon_${size}x${size}@2x.png"
done
iconutil -c icns "$set_dir" -o assets/AppIcon.icns
rsvg-convert -w 256 -h 256 assets/icon.svg -o docs/icon.png
echo "Wrote assets/AppIcon.icns"
