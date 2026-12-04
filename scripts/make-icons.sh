#!/usr/bin/env bash
# Draws the app icon (an orange rounded square with "Hc") with ImageMagick and
# writes the files the packages use. Run from the repository root.
set -euo pipefail
out=packaging
font=crates/app/assets/fonts/Inter-SemiBold.otf
convert -size 1024x1024 xc:none \
  -fill '#f0742b' -draw 'roundrectangle 64,64 959,959 200,200' \
  -font "$font" -pointsize 430 -fill white -gravity center -annotate +0+18 'Hc' \
  "$out/icon-1024.png"
convert "$out/icon-1024.png" -resize 512x512 "$out/icon-512.png"
convert "$out/icon-1024.png" -resize 256x256 "$out/icon-256.png"
# Windows: one .ico with the sizes Explorer asks for.
convert "$out/icon-1024.png" -define icon:auto-resize=256,128,64,48,32,16 "$out/icon.ico"
# The window icon, as raw RGBA so the app needs no image decoder.
convert "$out/icon-1024.png" -resize 128x128 -depth 8 rgba:crates/app/assets/icon-128.rgba
