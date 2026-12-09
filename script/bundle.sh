#!/usr/bin/env bash
# Builds dist/Trellis.app: the GPUI app, the `trellis` CLI beside it, PDFium for
# the PDF viewer, and an Info.plist registering the trellis:// scheme and
# PDF/BibTeX/RIS documents.
#   script/bundle.sh            release build
#   script/bundle.sh --debug    debug build (faster)
set -euo pipefail
cd "$(dirname "$0")/.."

profile=release
flag=--release
if [[ "${1:-}" == "--debug" ]]; then profile=debug; flag=; fi

script/fetch-pdfium.sh
cargo build $flag -p trellis-app -p trellis-cli

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app=dist/Trellis.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$app/Contents/Frameworks"
cp "target/$profile/TrellisApp" "$app/Contents/MacOS/TrellisApp"
cp "target/$profile/trellis" "$app/Contents/MacOS/trellis"
# The PDF viewer loads PDFium from here at runtime.
cp vendor/pdfium/lib/libpdfium.dylib "$app/Contents/Frameworks/libpdfium.dylib"
cp vendor/pdfium/LICENSE "$app/Contents/Resources/PDFium-LICENSE"
[[ -f assets/AppIcon.icns ]] && cp assets/AppIcon.icns "$app/Contents/Resources/AppIcon.icns"

sed "s/@VERSION@/$version/g" assets/Info.plist > "$app/Contents/Info.plist"

# Ad-hoc signature so Gatekeeper and Launch Services accept the local build.
codesign --force --deep --sign - "$app" >/dev/null
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$app" || true
echo "Built $app"
