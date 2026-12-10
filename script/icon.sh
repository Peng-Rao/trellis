#!/usr/bin/env bash
# Renders assets/icon.svg into the app icons: assets/AppIcon.icns (macOS),
# assets/linux/trellis.png and assets/windows/trellis.ico. Needs rsvg-convert
# (brew install librsvg) and python3; the icons are committed, so building
# does not.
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
rsvg-convert -w 512 -h 512 assets/icon.svg -o assets/linux/trellis.png

# A Windows .ico holding PNG images at the usual sizes.
ico_dir=$(dirname "$set_dir")/ico
mkdir -p "$ico_dir"
for size in 16 32 48 64 128 256; do
  rsvg-convert -w $size -h $size assets/icon.svg -o "$ico_dir/$size.png"
done
python3 - "$ico_dir" assets/windows/trellis.ico <<'EOF'
import struct, sys
src, out = sys.argv[1], sys.argv[2]
sizes = [16, 32, 48, 64, 128, 256]
images = [open(f"{src}/{s}.png", "rb").read() for s in sizes]
data = bytearray(struct.pack("<HHH", 0, 1, len(sizes)))
offset = 6 + 16 * len(sizes)
for size, png in zip(sizes, images):
    data += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(png), offset)
    offset += len(png)
for png in images:
    data += png
open(out, "wb").write(data)
EOF
echo "Wrote assets/AppIcon.icns, assets/linux/trellis.png and assets/windows/trellis.ico"
