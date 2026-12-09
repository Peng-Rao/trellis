#!/usr/bin/env bash
# Builds dist/Lattice.app: the GPUI app, the `lattice` CLI beside it, and an
# Info.plist registering the lattice:// scheme and PDF/BibTeX/RIS documents.
#   script/bundle.sh            release build
#   script/bundle.sh --debug    debug build (faster)
set -euo pipefail
cd "$(dirname "$0")/.."

profile=release
flag=--release
if [[ "${1:-}" == "--debug" ]]; then profile=debug; flag=; fi

cargo build $flag -p lattice-app -p lattice-cli

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app=dist/Lattice.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "target/$profile/LatticeApp" "$app/Contents/MacOS/LatticeApp"
cp "target/$profile/lattice" "$app/Contents/MacOS/lattice"
[[ -f assets/AppIcon.icns ]] && cp assets/AppIcon.icns "$app/Contents/Resources/AppIcon.icns"

sed "s/@VERSION@/$version/g" assets/Info.plist > "$app/Contents/Info.plist"

# Ad-hoc signature so Gatekeeper and Launch Services accept the local build.
codesign --force --deep --sign - "$app" >/dev/null
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$app" || true
echo "Built $app"
