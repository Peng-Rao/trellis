#!/usr/bin/env bash
# Downloads the prebuilt PDFium library Trellis renders and reads PDFs with,
# into vendor/pdfium/lib (ignored by git). The release is pinned to the PDFium
# API that pdfium-render's `pdfium_8179` feature binds, and every download's
# SHA-256 is checked.
#
# Platforms: macOS on Apple silicon, Linux on x64 or arm64, Windows on x64 or
# arm64 (run it from Git Bash). Set PDFIUM_PLATFORM to one of mac-arm64,
# linux-x64, linux-arm64, win-x64 or win-arm64 to override the detection.
set -euo pipefail
cd "$(dirname "$0")/.."

release=chromium/8179
dest=vendor/pdfium

detect() {
    local os arch
    case "$(uname -s)" in
        Darwin) os=mac ;;
        Linux) os=linux ;;
        MINGW* | MSYS* | CYGWIN*) os=win ;;
        *) echo "unsupported system: $(uname -s)" >&2; exit 1 ;;
    esac
    case "$(uname -m)" in
        arm64 | aarch64) arch=arm64 ;;
        x86_64 | amd64) arch=x64 ;;
        *) echo "unsupported architecture: $(uname -m)" >&2; exit 1 ;;
    esac
    echo "$os-$arch"
}
platform=${PDFIUM_PLATFORM:-$(detect)}

case "$platform" in
    mac-arm64) sha256=44b7c6f55dd33454d0909728bd0adf6c86a8e141b36f07a6b6f50e228e1dfb46 member=lib/libpdfium.dylib ;;
    linux-x64) sha256=b4766a6bf2856efbcc6c3cc7d6ae9022bdc6bb36ddc1acdd92d1f1873f773f4b member=lib/libpdfium.so ;;
    linux-arm64) sha256=18bb6d568257b28d14f6c3b8bfb48caf73d4615b319ca4d43b424c2a03431d9f member=lib/libpdfium.so ;;
    win-x64) sha256=836a77c9053f624839c66010cddea7b675628a36b8831d2330178bb169d241b6 member=bin/pdfium.dll ;;
    win-arm64) sha256=9c659bf0cd9bdefcbf7ec0e4b1675c2961e0fdfd4ce097b411efd9742832fe06 member=bin/pdfium.dll ;;
    *) echo "no PDFium build for $platform" >&2; exit 1 ;;
esac
asset=pdfium-$platform.tgz
library=$(basename "$member")

if [[ -f "$dest/lib/$library" && "$(cat "$dest/RELEASE" 2>/dev/null)" == "$release $platform" ]]; then
    exit 0
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
curl -fsSL --retry 3 -o "$tmp/$asset" \
    "https://github.com/bblanchon/pdfium-binaries/releases/download/$release/$asset"
if command -v sha256sum >/dev/null; then
    echo "$sha256  $tmp/$asset" | sha256sum -c - >/dev/null
else
    echo "$sha256  $tmp/$asset" | shasum -a 256 -c - >/dev/null
fi

rm -rf "$dest"
mkdir -p "$tmp/x" "$dest/lib"
tar -xzf "$tmp/$asset" -C "$tmp/x" "$member" LICENSE
mv "$tmp/x/$member" "$dest/lib/$library"
mv "$tmp/x/LICENSE" "$dest/LICENSE"
echo "$release $platform" > "$dest/RELEASE"
echo "Fetched PDFium $release ($platform) into $dest"
