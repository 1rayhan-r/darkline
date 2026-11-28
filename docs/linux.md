# Linux

Checked on Ubuntu 26.04, GNOME 50 on Wayland (and X11 through Xwayland), NVIDIA RTX 5090 beside
an AMD iGPU, Rust 1.99.1. Numbers are in `docs/perf.md` ("Linux"), Rune-side issues in
`docs/rune-gaps.md` (items 7–14).

## Build and packages

- **Build:** `libxkbcommon-dev` is the only build dependency (see the README for a way without
  root). Our Linux box has no sudo: its `~/.cargo/config.toml` sets `LIBRARY_PATH` (`[env]`) to that no-root `libxkbcommon.so`. The binaries link only libc; Rune loads Wayland, X11, xkbcommon, Vulkan and fontconfig at
  run time.
- **Run time:** a Vulkan driver (`libvulkan1` with Mesa or NVIDIA), `libwayland-client0`,
  `libxkbcommon0`, fontconfig, `xdg-desktop-portal` for the file dialog, and on X11
  `libxkbcommon-x11-0` (Rune panics at start without it).
- **Install and packages:** `scripts/package-linux.sh install` (`~/.local`), `deb`, `rpm`, `appimage`;
  `scripts/release-linux.sh` builds all of a release's Linux files for glibc 2.28 and musl
  (`docs/releasing.md`). The desktop entry, icons (`apps/desktop/assets/icon`, hicolor 16 to 512 and
  scalable) and Wayland `app_id` are all `BUNDLE_ID` from `apps/desktop/src/brand.rs`;
  the desktop binary is `<name>-desktop`, next to the CLI. `BUNDLE_OCR_MODELS=1` puts the PP-OCR
  models in `share/<BUNDLE_ID>/ocr-models`, where the app finds them.

## What works

| | |
|---|---|
| Window | Wayland (GNOME), X11 (Xwayland); Rune draws the caption buttons over our tab row where GNOME draws no frame; on X11 the window manager's frame sits above it |
| Tabs in the titlebar | rune-kit `WindowTitlebar` and `TabStrip`: clear of the caption buttons and centred with them, shrink then scroll, empty space moves the window, a double click maximises |
| Fractional scaling | crisp at 1.25, 1.333, 1.5: tiles render at zoom × the compositor's scale |
| Tabs, selection, copy | yes; copy reaches the Wayland clipboard through Xwayland (Rune gap 8) |
| Shortcuts | Ctrl for ⌘, Ctrl+Alt for ⌥⌘; tooltips and hints say so |
| File dialog | the XDG portal (GNOME's chooser), filtered to PDFs |
| Drag and drop | files from other apps open in tabs |
| Session restore | `$XDG_STATE_HOME/<BUNDLE_ID>/session.json` |
| OCR | PP-OCR (models from `crates/ocr/scripts/fetch-models.sh`) |

## Testing on Linux

- Headless snapshots work as on macOS (`--snap`, `--script`, `docs/cli.md`).
- `scripts/linux-nested/check.sh [scale]` starts a headless GNOME Shell on its own D-Bus session,
  settings and runtime dir, at a fractional scale, and checks rendering, copy, the portal dialog,
  drag and drop and session restore in real Wayland windows, with screenshots in `out/linux/`. Its
  helpers drive input through Mutter's RemoteDesktop API and take screenshots through the portal;
  they refuse to run outside the nested session, so they never touch your desktop. The headless
  shell doesn't give a new window keyboard focus: click into it (`mouse.py SCALE at X Y click`)
  before sending keys, or they reach nothing. `mouse.py` types text (`type 'Ada Lovelace'`, Shift
  for capitals and symbols), and takes `key Tab`, `shift Tab`, `key BackSpace`, `ctrl s` and the
  like. Mutter drops the first key event of a RemoteDesktop session typing into a window an
  earlier session typed into (in GTK too); `mouse.py` and `rd.py` open each session with a Shift
  tap and a 0.1 s pause, so no character is lost.
- `scripts/linux-nested/titlebar.sh [scale]` does the same for the tabs in the titlebar, on Wayland
  and X11: a normal window, 12 and 40 tabs, maximised by a double click and by the button, restored,
  moved by dragging empty titlebar space, full screen; screenshots in `out/titlebar/` to look at.
- `scripts/linux-nested/edit.sh [scale]` checks editing the same way: the page sidebar, a page
  dragged to a new place, a PDF dropped in from a GTK window, the unsaved-changes question on
  closing, Save, `qpdf --check` on the result and the saved file reopened; screenshots in
  `out/edit/`. Keys sent through Mutter's RemoteDesktop don't reach Rune's window there, so the
  shortcuts and the page menu are checked headless (`--script`). Like every script here it draws
  GPU pages, as users get them (`READER_GPU=0` for CPU tiles); until Rune `cbd135ff` they ran CPU
  tiles, because FIFO presentation's barrier let the compositor hold GPU frames for seconds. Hot corners are off in the
  nested session (`start.sh`): `pointer.py` homes the pointer in the top-left corner.
- `scripts/linux-nested/markup.sh [scale]`: markup the same way: the Markup button, a highlight
  dragged over text, a rectangle, ink, an arrow and a note drawn, the rectangle picked and moved,
  Save from the question closing asks, the annotations read back by the CLI, `qpdf --check`, the
  file reopened; then a redaction marked with the Redact tool, confirmed and applied, and saved as
  a checked rewrite; screenshots in `out/markup/`.
- `scripts/linux-nested/crop.sh [scale]`: crop driven by a window script (`--window-script`: Rune
  replays it into the real window, which then ignores the system's pointer): Ctrl+K opens crop
  mode with the box fitted to the page's content, a new box dragged, its corner pulled and the box
  moved, the row's Crop, Ctrl+S; the saved page read back by the CLI is the dragged box, the
  original bytes kept, `qpdf --check`; then Page Size… with A4 and Change Size; screenshots in
  `out/crop/`. It waits on the app's trace lines, since the script's clock starts at the window's
  first GPU frame, seconds after its first page shows.
- `scripts/linux-nested/forms.sh [scale]`: the IRS W-4 (`corpus/form_irs_fw4.pdf`) filled:
  check boxes clicked on and off, the first name typed, Tab, the last name typed, Save from the question
  closing asks, the values read back by the CLI's `forms`, the original bytes kept (an update),
  `qpdf --check`, the file reopened; screenshots in `out/forms/`.
- `scripts/linux-nested/text.sh [scale]`: Edit Text on the paper's title: a character the
  embedded subset lacks shown before anything changes and Esc leaving it, End, typing, Return,
  BackSpace, Ctrl+S; the title read back by the CLI, the original bytes kept, `qpdf --check`;
  screenshots in `out/text/`.
- `scripts/linux-nested/sign.sh [scale]`: a signature drawn on New Signature's pad from the
  markup row's Sign button, placed and moved, Save from the question closing asks, the stamp
  read back by the CLI, the original bytes kept (an update), `qpdf --check`; a second launch
  finds it kept; screenshots in `out/sign/`.
- `scripts/linux-nested/page-image.sh [scale]`: the paper's figure (page 3, extracted) picked by a
  click with markup's Select, dragged, shrunk by its top-right corner with its shape kept,
  BackSpace and Ctrl+Z, Ctrl+S; the CLI reads it back where it was put, the original bytes kept
  (an update), `qpdf --check`; screenshots in `out/page-image/`.
- `scripts/linux-nested/image.sh [scale]`: a transparent PNG dragged from a GTK window over page 1
  rings the page in the accent (`POINTER_HOLD` keeps the button down for the screenshot, which
  cancels that drag), then dropped lands where it's dropped, moved by its body, resized by a corner with its shape kept,
  BackSpace removes it and Ctrl+Z brings it back, Ctrl+S; the CLI lists it, the original bytes
  kept (an update), `qpdf --check`; screenshots in `out/image/`.
- `scripts/linux-nested/nav.sh [scale]`: Back and Forward in the paper: Go to Page from the page
  number, a citation link followed, then Alt+Left, mouse button 4 (`mouse.py ... back`), mouse
  button 5 (`forward`) and Alt+Right, each place back within a point (`scripts/nav-check.py` on the
  trace; `scripts/nav-check.sh` is the same headless), then a web link: its address in a pill, and
  the click reaching the desktop portal's `OpenURI` on the nested session's own bus (`dbus-monitor`;
  headless runs and `READER_LINKS_DRY=1` never open links); screenshots in `out/nav/`. Other agents run
  their own nested sessions on this machine: give yours its own `NESTED_ROOT`
  (`NESTED_ROOT=/tmp/reader-nested-nav`), or one's `start.sh` or `stop.sh` ends another's shell.
- `scripts/linux-nested/image-drop.sh [scale]`: PNGs and JPEGs dragged from a GTK window into
  the page sidebar (the line between pages 1 and 2 while hovering; two pages inserted there,
  saved as an update, `qpdf --check`, sizes read back), onto an empty window (a new untitled
  document; Ctrl+S opens the portal's save dialog suggesting `Untitled.pdf`; pages in order,
  the JPEGs byte for byte, the cache file gone once saved) and onto a page (added to it);
  screenshots in `out/image-drop/`. Runs in its own nested session (`NESTED_ROOT` defaults to
  `/tmp/reader-nested-image-drop`).
- `scripts/linux-nested/document.sh [scale]`: the page's right-click menu with the document
  items, and an encrypted file asking for its password (a wrong one refused, the right one
  opening it), replayed by the app (`--window-script`); screenshots in `out/document/`. Picking
  from pop-up menus doesn't work in the nested session, so the dialogs are checked headless.
- `scripts/linux-nested/export.sh [scale]`: File ▸ Export ▸ Markdown… from the ≡ menu, its sheet,
  Export… bringing up the portal's save dialog, and Copy as Markdown (Ctrl+A, Ctrl+Shift+C), in
  its own nested session (`NESTED_ROOT` defaults to `/tmp/reader-nested-export`); screenshots in
  `out/export-nested/`. `scripts/export-check.sh` runs the whole export headless, the save dialog
  answered by the script, and checks the files written.
- `scripts/launch.sh` (launch timing), `scripts/perf.sh` and `scripts/compare-linux.sh` (other
  readers) run on Linux.
