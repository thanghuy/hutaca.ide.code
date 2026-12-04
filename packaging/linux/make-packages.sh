#!/usr/bin/env bash
# Builds a .deb and a .tar.gz from a hutaca binary.
# usage: packaging/linux/make-packages.sh VERSION BINARY OUTDIR [ARCH]
set -euo pipefail
version=$1 bin=$2 out=$3 arch=${4:-amd64}
mkdir -p "$out"
work=$(mktemp -d)

# .tar.gz: the binary with its desktop file and icon.
name=hutaca-$version-linux-x64
mkdir -p "$work/$name/scripts"
install -m 755 "$bin" "$work/$name/hutaca"
cp README.md LICENSE packaging/linux/hutaca.desktop "$work/$name/"
cp packaging/icon-256.png "$work/$name/hutaca.png"
cp scripts/install-debuggers.sh "$work/$name/scripts/"
tar -C "$work" -czf "$out/$name.tar.gz" "$name"

# .deb
root=$work/deb
install -D -m 755 "$bin" "$root/usr/bin/hutaca"
install -D -m 644 packaging/linux/hutaca.desktop "$root/usr/share/applications/hutaca.desktop"
install -D -m 644 packaging/icon-256.png "$root/usr/share/icons/hicolor/256x256/apps/hutaca.png"
install -D -m 644 packaging/icon-512.png "$root/usr/share/icons/hicolor/512x512/apps/hutaca.png"
install -D -m 644 LICENSE "$root/usr/share/doc/hutaca/copyright"
install -D -m 755 scripts/install-debuggers.sh "$root/usr/share/hutaca/scripts/install-debuggers.sh"
size=$(du -sk "$root/usr" | cut -f1)
mkdir -p "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<CONTROL
Package: hutaca
Version: $version
Section: devel
Priority: optional
Architecture: $arch
Installed-Size: $size
Depends: libc6, libgtk-3-0, libxkbcommon0, libgl1
Maintainer: Hutaca <noreply@hutaca.dev>
Homepage: https://github.com/thanghuy/hutaca.ide.code
Description: Small, fast IDE to run and debug web and C# projects
 Hutaca IDE opens a folder, finds its .NET and Angular/React projects,
 runs and debugs them, and shows which functions call the current one
 (Ctrl+F12). It has a real terminal and stays light.
CONTROL
dpkg-deb --build --root-owner-group "$root" "$out/hutaca_${version}_$arch.deb" >/dev/null
ls -1 "$out"
