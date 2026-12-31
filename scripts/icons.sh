#!/bin/sh
# Makes the icon files of each system from packaging/icons/mockaw.svg. Needs ImageMagick and, for
# the .icns, macOS. The results are committed.
set -e
cd "$(dirname "$0")/../packaging/icons"
for size in 16 32 48 64 128 256 512 1024; do
    magick -background none -density 384 mockaw.svg -resize "${size}x${size}" "PNG32:$size.png"
done
magick 16.png 32.png 48.png 64.png 128.png 256.png mockaw.ico
mkdir mockaw.iconset
for size in 16 32 128 256 512; do
    cp "$size.png" "mockaw.iconset/icon_${size}x${size}.png"
    cp "$((size * 2)).png" "mockaw.iconset/icon_${size}x${size}@2x.png"
done
iconutil --convert icns --output mockaw.icns mockaw.iconset
mv 256.png mockaw-256.png
mv 512.png mockaw-512.png
rm -r mockaw.iconset 16.png 32.png 48.png 64.png 128.png 1024.png
