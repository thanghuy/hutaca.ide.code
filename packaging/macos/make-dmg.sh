#!/usr/bin/env bash
# Builds Hutaca.app and a .dmg from a hutaca binary. Runs on macOS.
# usage: packaging/macos/make-dmg.sh VERSION BINARY OUTDIR
set -euo pipefail
version=$1 bin=$2 out=$3
work=$(mktemp -d)
app="$work/stage/Hutaca IDE.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/scripts" "$out"
cp "$bin" "$app/Contents/MacOS/hutaca"
chmod +x "$app/Contents/MacOS/hutaca"
sed "s/@VERSION@/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
cp scripts/install-debuggers.sh "$app/Contents/Resources/scripts/"
cp README.md LICENSE "$app/Contents/Resources/"

# The icon, from the 1024 px PNG.
set=$work/Hutaca.iconset
mkdir "$set"
for s in 16 32 128 256 512; do
  sips -z $s $s packaging/icon-1024.png --out "$set/icon_${s}x${s}.png" >/dev/null
  sips -z $((s * 2)) $((s * 2)) packaging/icon-1024.png --out "$set/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$set" -o "$app/Contents/Resources/Hutaca.icns"

# Not notarized: sign ad hoc so it runs on Apple silicon.
codesign --force --deep --sign - "$app"

ln -s /Applications "$work/stage/Applications"
dmg="$out/Hutaca-$version-macos-universal.dmg"
hdiutil create -volname "Hutaca IDE" -srcfolder "$work/stage" -ov -format UDZO "$dmg"
echo "$dmg"
