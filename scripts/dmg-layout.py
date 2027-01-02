#!/usr/bin/env python3
"""Makes packaging/dmg/DS_Store: the Finder window of the macOS disk image.

Run by hand on macOS, only when the layout below or the volume or file names change. Not part of
the build: the result is committed. It needs two packages, best in a throwaway environment:

    python3 -m venv /tmp/dmg-venv
    /tmp/dmg-venv/bin/pip install ds_store==1.3.4 mac_alias==2.2.4
    /tmp/dmg-venv/bin/python scripts/dmg-layout.py

The background picture itself may change without running this again. scripts/dmg-background.sh
draws the arrow and the mist under the names for the icon positions below: change both together.
"""

import os
import shutil
import subprocess
import tempfile
from pathlib import Path

from ds_store import DSStore
from mac_alias import Alias

VOLUME = "Mockaw"
BACKGROUND = "background.jpg"
WINDOW = (660, 440)  # the picture, in points
# Finder counts its title bar into the window's height.
TITLE_BAR = 32
ICON_SIZE = 144
TEXT_SIZE = 13
# Icon centres. The folder is wider than the app's icon, so equal gaps to the arrow and equal
# margins, as seen, are not equal numbers here.
ICONS = {"Mockaw.app": (180, 195), "Applications": (471, 195)}
# Only seen with hidden files shown: kept out of the picture.
HIDDEN = {".background": (180, 600), ".DS_Store": (330, 600), ".fseventsd": (480, 600)}


def run(*command):
    subprocess.run(command, check=True)


def write_store(volume, out):
    alias = Alias.for_file(os.path.realpath(volume / ".background" / BACKGROUND))
    # The image is mounted in a temporary folder here, and under /Volumes for everyone else.
    alias.volume.posix_path = f"/Volumes/{VOLUME}"
    if alias.target.posix_path != f"/.background/{BACKGROUND}".encode():
        raise SystemExit(f"the alias points at {alias.target.posix_path}")

    with DSStore.open(str(out), "w+") as store:
        store["."]["vSrn"] = ("long", 1)
        store["."]["bwsp"] = {
            "ContainerShowSidebar": False,
            "ShowPathbar": False,
            "ShowSidebar": False,
            "ShowStatusBar": False,
            "ShowTabView": False,
            "ShowToolbar": False,
            "SidebarWidth": 0,
            "WindowBounds": f"{{{{200, 120}}, {{{WINDOW[0]}, {WINDOW[1] + TITLE_BAR}}}}}",
        }
        # No `pBBk` bookmark: with one, macOS 26.2 and later shows no background.
        store["."]["icvp"] = {
            "viewOptionsVersion": 1,
            "arrangeBy": "none",
            "backgroundType": 2,
            "backgroundImageAlias": alias.to_bytes(),
            "backgroundColorRed": 1.0,
            "backgroundColorGreen": 1.0,
            "backgroundColorBlue": 1.0,
            "gridOffsetX": 0.0,
            "gridOffsetY": 0.0,
            "gridSpacing": 100.0,
            "iconSize": float(ICON_SIZE),
            "textSize": float(TEXT_SIZE),
            "labelOnBottom": True,
            "showIconPreview": True,
            "showItemInfo": False,
            "scrollPositionX": 0.0,
            "scrollPositionY": 0.0,
        }
        for name, position in (ICONS | HIDDEN).items():
            store[name]["Iloc"] = position


def main():
    root = Path(__file__).resolve().parent.parent
    dmg = root / "packaging" / "dmg"
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        staging = tmp / "staging"
        (staging / ".background").mkdir(parents=True)
        shutil.copy(dmg / BACKGROUND, staging / ".background" / BACKGROUND)
        image = tmp / "layout.dmg"
        volume = tmp / "volume"
        run(
            "hdiutil",
            "create",
            "-quiet",
            "-volname",
            VOLUME,
            "-fs",
            "HFS+",
            "-format",
            "UDRW",
            "-srcfolder",
            staging,
            image,
        )
        run("hdiutil", "attach", "-quiet", "-nobrowse", "-mountpoint", volume, image)
        try:
            write_store(volume, tmp / "DS_Store")
        finally:
            run("hdiutil", "detach", "-quiet", volume)
        shutil.copy(tmp / "DS_Store", dmg / "DS_Store")
    print(f"wrote {dmg / 'DS_Store'}")


if __name__ == "__main__":
    main()
