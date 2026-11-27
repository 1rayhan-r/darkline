# The installer window

How the macOS disk image looks when it opens: a fixed 660 × 400 window with no toolbar or sidebar,
the app's 128 pt icon on the left and Applications on the right, a pixel arrow between them on a
dark background, and the app's icon as the volume's. It's made the way Hex makes its DMG window.

| File | What it is |
|---|---|
| `background.ts` | Draws the background (colours from rune_theme_opencode's dark theme, the caption with `scripts/brand.sh`'s name). |
| `layout.py` | The Finder layout: window size, icon size, positions (`dmgbuild` settings). |
| `render.sh` | Makes the two files below from those. |
| `background.tiff` | Generated: the background at 1× and 2× (Retina). |
| `DS_Store` | Generated: the layout, as Finder reads it from the volume's `.DS_Store`. It names the volume and the app, so re-render after a rename. |

`.github/release/make-dmg.sh` puts them in every DMG, locally (`scripts/release-macos.sh`) and in
CI's signing job, with `apps/desktop/assets/icon/icon.icns` as `.VolumeIcon.icns`. Nothing there
needs Finder or Python.

To restyle, or after a rename, edit `background.ts` or `layout.py`, then on a Mac with Bun and
python3 (`dmgbuild` 1.6.7 goes in a throwaway venv):

```sh
apps/desktop/assets/dmg/render.sh
```

and commit what changed.
