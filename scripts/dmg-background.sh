#!/bin/sh
# Makes packaging/dmg/background.jpg, the picture behind the icons of the macOS disk image: 1320x880
# px at 144 dpi, which Finder shows as 660x440 points. Needs ImageMagick. The result is committed.
#
#   scripts/dmg-background.sh picture.png   from a picture of 1320x880 px or any larger 3:2 size
#   scripts/dmg-background.sh               the stand-in, drawn here
#
# The arrow and a patch of mist under each name are drawn on top, for the icon positions of scripts/dmg-layout.py:
# change both together.
set -eu
[ $# -eq 0 ] || picture=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
cd "$(dirname "$0")/.."
out=packaging/dmg/background.jpg
size=1320x880
mist='#eef4f3'
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# One leaf, stalk at 0,0 and tip 400 px away: leaf X Y ANGLE SCALE COLOUR (angle 0 points up)
leaf() {
    echo "push graphic-context translate $1,$2 rotate $3 scale $4,$4
        fill '$5' stroke none path 'M 0,0 C -150,-90 -130,-290 0,-400 C 130,-290 150,-90 0,0 Z'
        fill none stroke '$mist' stroke-opacity 0.25 stroke-width 5 stroke-linecap round
        path 'M 0,-20 Q 14,-200 0,-370'
        pop graphic-context"
}

if [ $# -eq 0 ]; then
    {
        # Back to front: canopy and sides, then the corners.
        leaf 300 -110 165 0.62 '#1f6b4f'
        leaf 520 -90 195 0.55 '#14233c'
        leaf 760 -130 170 0.66 '#2859a6'
        leaf 1010 -90 190 0.56 '#1f6b4f'
        leaf 420 990 12 0.6 '#14233c'
        leaf 700 1010 -18 0.66 '#1f6b4f'
        leaf 950 990 14 0.62 '#2859a6'
        leaf -110 300 100 0.6 '#1f6b4f'
        leaf -130 540 78 0.66 '#14233c'
        leaf 1430 330 262 0.64 '#14233c'
        leaf 1430 580 282 0.6 '#1f6b4f'
        leaf -40 -40 104 0.72 '#0f3d33'
        leaf -40 -40 164 0.72 '#14233c'
        leaf -40 -40 134 0.8 '#1f6b4f'
        leaf 1360 -40 196 0.72 '#0f3d33'
        leaf 1360 -40 256 0.72 '#14233c'
        leaf 1360 -40 226 0.8 '#2859a6'
        leaf -40 920 16 0.72 '#14233c'
        leaf -40 920 76 0.72 '#0f3d33'
        leaf -40 920 46 0.8 '#2859a6'
        leaf 1360 920 -16 0.72 '#2859a6'
        leaf 1360 920 -76 0.72 '#0f3d33'
        leaf 1360 920 -46 0.8 '#1f6b4f'
        leaf -30 700 55 0.42 '#d9911f'
        leaf 1350 170 238 0.42 '#d9911f'
    } >"$tmp/art.mvg"
    magick -size "$size" "xc:$mist" -draw "@$tmp/art.mvg" "PNG24:$tmp/art.png"
else
    magick "${picture}[0]" -auto-orient -colorspace sRGB -background "$mist" -flatten \
        -resize "$size^" -gravity center -extent "$size" "PNG24:$tmp/art.png"
fi

# Finder writes the names in near-black over a picture. A patch of pale mist under each name keeps
# it readable on any picture, and hardly shows in a bright clearing.
magick -size "$size" xc:none -fill "$mist" \
    -draw 'ellipse 360,574 165,48 0,360' -draw 'ellipse 942,574 165,48 0,360' \
    -channel RGBA -blur 0x16 "PNG32:$tmp/mist.png"

magick "$tmp/art.png" "$tmp/mist.png" -composite \
    -fill none -stroke "$mist" -strokewidth 34 -draw "stroke-linecap round stroke-linejoin round
        path 'M 550,390 L 734,390 M 690,346 L 734,390 L 690,434'" \
    -stroke '#2859a6' -strokewidth 18 -draw "stroke-linecap round stroke-linejoin round
        path 'M 550,390 L 734,390 M 690,346 L 734,390 L 690,434'" \
    -strip -units PixelsPerInch -density 144 -quality 90 -define jpeg:extent=490kb "$out"

# 4.5:1 against Finder's label colour, #272727, needs a relative luminance of 0.267 behind it.
for x in 300 882; do
    darkest=$(magick "$out" -crop "120x28+$x+560" +repage -colorspace RGB -colorspace Gray \
        -format '%[fx:minima]' info:)
    if ! awk -v l="$darkest" 'BEGIN { exit !(l >= 0.267) }'; then
        echo "$out: too dark behind a label (luminance $darkest)" >&2
        exit 1
    fi
done
echo "wrote $out, $(($(wc -c <"$out"))) bytes"
