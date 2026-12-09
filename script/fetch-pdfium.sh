#!/usr/bin/env bash
# Downloads the prebuilt PDFium library the built-in PDF viewer renders with,
# into vendor/pdfium (ignored by git). The release is pinned to the PDFium API
# that pdfium-render's `pdfium_8179` feature binds, and its SHA-256 is checked.
# Apple silicon only.
set -euo pipefail
cd "$(dirname "$0")/.."

release=chromium/8179
asset=pdfium-mac-arm64.tgz
sha256=44b7c6f55dd33454d0909728bd0adf6c86a8e141b36f07a6b6f50e228e1dfb46
dest=vendor/pdfium

if [[ -f "$dest/lib/libpdfium.dylib" && "$(cat "$dest/RELEASE" 2>/dev/null)" == "$release" ]]; then
    exit 0
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
curl -fsSL --retry 3 -o "$tmp/$asset" \
    "https://github.com/bblanchon/pdfium-binaries/releases/download/$release/$asset"
echo "$sha256  $tmp/$asset" | shasum -a 256 -c - >/dev/null

rm -rf "$dest"
mkdir -p "$dest"
tar -xzf "$tmp/$asset" -C "$dest" lib/libpdfium.dylib LICENSE
echo "$release" > "$dest/RELEASE"
echo "Fetched PDFium $release into $dest"
