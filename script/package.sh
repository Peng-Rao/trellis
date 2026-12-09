#!/usr/bin/env bash
# Builds a release of Trellis for this system into dist/:
#   macOS    dist/Trellis-macos-arm64.zip   (Trellis.app, from script/bundle.sh)
#   Linux    dist/Trellis-linux-<arch>.tar.gz
#   Windows  dist/Trellis-windows-<arch>.zip   (run from Git Bash)
# Each holds the app, the `trellis` CLI and the PDFium library the app loads
# from beside itself.
set -euo pipefail
cd "$(dirname "$0")/.."

case "$(uname -m)" in
    arm64 | aarch64) arch=arm64 ;;
    *) arch=x64 ;;
esac

case "$(uname -s)" in
    Darwin)
        script/bundle.sh
        rm -f "dist/Trellis-macos-$arch.zip"
        ditto -c -k --keepParent dist/Trellis.app "dist/Trellis-macos-$arch.zip"
        echo "Built dist/Trellis-macos-$arch.zip"
        exit 0
        ;;
    Linux) os=linux exe= lib=libpdfium.so ;;
    MINGW* | MSYS* | CYGWIN*) os=windows exe=.exe lib=pdfium.dll ;;
    *) echo "unsupported system: $(uname -s)" >&2; exit 1 ;;
esac

script/fetch-pdfium.sh
cargo build --release --locked -p trellis-app -p trellis-cli

stage=dist/Trellis
rm -rf "$stage"
mkdir -p "$stage"
cp "target/release/TrellisApp$exe" "target/release/trellis$exe" "$stage/"
cp "vendor/pdfium/lib/$lib" "$stage/"
cp vendor/pdfium/LICENSE "$stage/PDFium-LICENSE"

if [[ $os == linux ]]; then
    out="dist/Trellis-linux-$arch.tar.gz"
    tar -czf "$out" -C dist Trellis
else
    out="dist/Trellis-windows-$arch.zip"
    rm -f "$out"
    powershell -NoProfile -Command "Compress-Archive -Path dist/Trellis -DestinationPath '$out'"
fi
echo "Built $out"
