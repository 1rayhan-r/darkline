# The app icon

Every build's icon comes from this folder, and nothing else names its files. The current icon is
the pixel derringer (candidate A).

| File | What it is, and what uses it |
|---|---|
| `icon.svg` | The master (1024 × 1024). Linux's scalable icon (`hicolor/scalable`). |
| `icon-<N>.svg` | The icon drawn for N px, which `generate.ts` renders at that size instead of the master: pixel art needs its own drawing at each size. |
| `png/icon-<N>.png` | Generated, 16 to 1024 px. Linux's `hicolor` icons, 16 to 512 (the .deb, .rpm, AppImage and install.sh), and the Linux window icon (256, `src/main.rs`). |
| `icon.icns` | Generated. macOS: `Contents/Resources/icon.icns` in the app (`scripts/bundle-macos.sh`). |
| `icon.ico` | Generated, 16 to 256 px. Windows: the executable's icon (`build.rs`, which `src/main.rs` hands to the windows) and the installer's (`packaging/windows/setup.iss`). |

## Replacing it

1. Put the new master at `icon.svg`. For each size drawn on its own, put `icon-<N>.svg` beside it
   (N one of 16, 32, 64, 128, 256, 512, 1024), and delete the old ones you don't replace, since an
   `icon-<N>.svg` wins over the master.
2. On a Mac (`iconutil` makes the `.icns`), with [Bun](https://bun.sh):

   ```sh
   cd apps/desktop/assets/icon && bun install && bun run generate.ts
   ```

3. Commit what changed. The next build of every package picks it up.
