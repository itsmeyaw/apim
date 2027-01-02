#!/bin/sh
# Stands in for appimagetool under `rune bundle`, to put `%F` into the desktop entry of the AppDir
# (see scripts/package.sh) and to add the licences of the AppImage runtime, which the other packages
# do not hold. The arguments end with the AppDir and the output file.
set -eu
for argument; do
    appdir=${last:-}
    last=$argument
done
sed -i 's/^Exec=mockaw-desktop$/Exec=mockaw-desktop %F/' \
    "$appdir"/*.desktop "$appdir"/usr/share/applications/*.desktop
cp "$(dirname "$0")/../packaging/appimage-runtime-licenses.txt" "$appdir/usr/share/mockaw-desktop/"
exec "$APPIMAGETOOL_REAL" "$@"
