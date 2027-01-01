#!/usr/bin/env bash
# Builds a release of Trellis for this system into dist/: an archive and an
# installer, both holding the app and the `trellis` CLI.
#
#   macOS    Trellis-<version>-macos-arm64.dmg     (drag to Applications)
#            Trellis-<version>-macos-arm64.zip     (Trellis.app)
#   Linux    trellis_<version>_<arch>.deb          (installs to /opt/trellis)
#            Trellis-<version>-linux-<arch>.tar.gz
#   Windows  Trellis-<version>-windows-x64-setup.exe  (Inno Setup; run from Git Bash)
#            Trellis-<version>-windows-x64.zip
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
case "$(uname -m)" in
    arm64 | aarch64) arch=arm64 deb_arch=arm64 ;;
    *) arch=x64 deb_arch=amd64 ;;
esac
mkdir -p dist

case "$(uname -s)" in
    Darwin) os=macos ;;
    Linux) os=linux exe= ;;
    MINGW* | MSYS* | CYGWIN*) os=windows exe=.exe ;;
    *) echo "unsupported system: $(uname -s)" >&2; exit 1 ;;
esac
base="Trellis-$version-$os-$arch"

if [[ $os == macos ]]; then
    script/bundle.sh
    rm -f "dist/$base.zip" "dist/$base.dmg"
    ditto -c -k --keepParent dist/Trellis.app "dist/$base.zip"
    # A disk image with the app and a shortcut to drag it onto.
    dmg=$(mktemp -d)
    ditto dist/Trellis.app "$dmg/Trellis.app"
    ln -s /Applications "$dmg/Applications"
    hdiutil create -quiet -volname "Trellis $version" -srcfolder "$dmg" -ov -format UDZO "dist/$base.dmg"
    rm -rf "$dmg"
    echo "Built dist/$base.zip and dist/$base.dmg"
    exit 0
fi

cargo build --release --locked -p trellis-app -p trellis-cli

stage=dist/Trellis
rm -rf "$stage"
mkdir -p "$stage"
cp "target/release/TrellisApp$exe" "target/release/trellis$exe" "$stage/"
# Trellis's own licence, and those of the third-party parts in the binaries,
# which have to go with them. The archives, the .deb and the Windows installer
# all take the whole folder.
cp LICENSE "$stage/LICENSE.txt"
cp assets/THIRD_PARTY_NOTICES.txt "$stage/"

if [[ $os == linux ]]; then
    tar -czf "dist/$base.tar.gz" -C dist Trellis

    # A .deb that installs to /opt/trellis, with a menu entry and `trellis`
    # on the PATH.
    root=$(mktemp -d)/trellis
    mkdir -p "$root/opt" "$root/usr/bin" "$root/usr/share/applications" \
        "$root/usr/share/icons/hicolor/512x512/apps" "$root/DEBIAN"
    cp -r "$stage" "$root/opt/trellis"
    ln -s /opt/trellis/TrellisApp "$root/usr/bin/trellis-app"
    ln -s /opt/trellis/trellis "$root/usr/bin/trellis"
    cp assets/linux/trellis.desktop "$root/usr/share/applications/"
    cp assets/linux/trellis.png "$root/usr/share/icons/hicolor/512x512/apps/trellis.png"
    cat > "$root/DEBIAN/control" <<EOF
Package: trellis
Version: $version
Architecture: $deb_arch
Maintainer: Trellis <https://github.com/Peng-Rao/trellis>
Homepage: https://github.com/Peng-Rao/trellis
Section: science
Priority: optional
Depends: libc6, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libxcb1, libx11-xcb1, libfontconfig1, libfreetype6, libvulkan1
Installed-Size: $(du -sk "$root/opt" | cut -f1)
Description: Lightweight reference manager
 Trellis keeps a copy of your PDFs in its own folder, fills in their
 metadata, opens papers in tabs with your reading progress, and turns
 highlights and notes into Markdown through templates.
EOF
    deb="dist/trellis_${version}_${deb_arch}.deb"
    # xz rather than the newer zstd default, so older Debian releases install it.
    dpkg-deb --root-owner-group -Zxz --build "$root" "$deb" >/dev/null
    echo "Built dist/$base.tar.gz and $deb"
else
    rm -f "dist/$base.zip"
    powershell -NoProfile -Command "Compress-Archive -Path dist/Trellis -DestinationPath 'dist/$base.zip'"

    # The setup program, compiled by Inno Setup. Git Bash would rewrite the
    # /D switches as paths, so argument conversion is off for this call.
    iscc=$(command -v iscc || command -v ISCC.exe || echo "/c/Program Files (x86)/Inno Setup 6/ISCC.exe")
    MSYS2_ARG_CONV_EXCL='*' "$iscc" /Q \
        "/DAppVersion=$version" \
        "/DSourceDir=$(cygpath -w "$PWD/$stage")" \
        "/DOutputDir=$(cygpath -w "$PWD/dist")" \
        "/DOutputName=$base-setup" \
        "$(cygpath -w "$PWD/assets/windows/trellis.iss")"
    echo "Built dist/$base.zip and dist/$base-setup.exe"
fi
