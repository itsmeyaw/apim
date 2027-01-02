# The window of the macOS disk image

The `.dmg` opens with Mockaw on the left, Applications on the right and an arrow between them.
`scripts/package.sh` copies two committed files into the image; Finder is not scripted:

- `packaging/dmg/background.jpg`: the picture, 1320x880 px at 144 dpi (660x440 points).
- `packaging/dmg/DS_Store`: the window size, the icon size and positions, and where the picture is.

## Change the picture

Needs ImageMagick. Take a picture of 1320x880 px or any larger 3:2 size, such as 1536x1024 (another
shape is cut at the edges), then commit the result of:

```sh
scripts/dmg-background.sh path/to/picture.png
```

The script scales it, draws the arrow and a patch of pale mist under each name, and writes
`background.jpg`. Without an argument it draws the stand-in.

Keep the middle 75% of the width and 60% of the height calm and light: Finder writes the names in
near-black, also in dark mode (seen on macOS 27). A viewer who shows Finder's status bar has the
bottom 28 points covered.

## Change the layout

Only for other positions, sizes or names: edit `scripts/dmg-layout.py` and run it as its first
lines say. Move the arrow and the mist in `scripts/dmg-background.sh` with the icons.
