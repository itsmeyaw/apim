#!/bin/sh
# Stands in for appimagetool under `rune bundle`, to put `%F` into the desktop entry of the AppDir
# (see scripts/package.sh). The arguments end with the AppDir and the output file.
set -eu
for argument; do
    appdir=${last:-}
    last=$argument
done
sed -i 's/^Exec=mockaw-desktop$/Exec=mockaw-desktop %F/' \
    "$appdir"/*.desktop "$appdir"/usr/share/applications/*.desktop
exec "$APPIMAGETOOL_REAL" "$@"
