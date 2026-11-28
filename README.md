# Derringer

A free, native PDF reader built in Rust on [Rune](https://github.com/anomalyco/rune). Super fast, crystal-clear rendering, instant loading, tabs, text selection, and OCR so text inside images can be selected like any other text. Fully usable headless: a command-line tool gives scripts and agents every reading tool. Page editing (reorder, rotate, delete, duplicate, insert, extract) and markup (highlights, notes, ink, shapes, saved as standard annotations) with undo; more editing to come. No AI features.

## Install

Releases are on GitHub for macOS (universal), Linux (x64, arm64) and Windows (x64, arm64). On macOS and Linux:

```sh
curl -fsSL https://github.com/kommander/derringer/releases/latest/download/install.sh | sh
```

It installs the app (in Applications on macOS; on Linux in `~/.local/bin`, with a launcher entry and icons) and the `derringer` command in `~/.local/bin`, after checking every download against the release's `SHA256SUMS`. `READER_CHANNEL=dev` installs the newest dev build, `READER_VERSION=<x.y.z>` a given release, `sh -s -- uninstall` removes it; on Alpine and other musl systems it installs the static `derringer` alone. Each release also has the DMG, the `.deb`, `.rpm` and AppImage, and the Windows installer. Building and signing releases: `docs/releasing.md`.

## Layout

| Path | Crate | What it is |
|---|---|---|
| `crates/core` | `reader-core` | Everything PDF: parsing, page rendering, text extraction and hit-testing, selection, search, background tile rendering. No UI dependencies, so a future mobile app can reuse it. |
| `crates/ocr` | `reader-ocr` | Text recognition for image content (scans, screenshots, figures), returning words with positions so the app can select them. |
| `crates/export` | `reader-export` | PDF to Markdown and plain text: headings, paragraphs, lists, code, tables, figures, footnotes, deterministically (`docs/export.md`). No UI dependencies. |
| `crates/ops` | `reader-ops` | A PDF's structure (fonts, images, annotations, forms, attachments, layers) and new PDFs from old ones (split, merge, pages, crop, compress, encrypt, stamps, redaction): operations with undo, incremental or streaming saves. |
| `apps/cli` | `reader-cli` | The `derringer` command: 36 commands to inspect, extract, render, diff and rewrite PDFs, with versioned JSON output, batch and MCP modes. No Rune. |
| `apps/desktop` | `reader-desktop` | The Rune desktop app: window, tabs, viewer, selection, copy, page editing (`src/edit/`). |

See `AGENTS.md` for the rules and `docs/` for decisions, performance, the CLI, Rune gaps and the test corpus; `docs/deferred.md` lists what we left for later on purpose.

## Build and run

Rust comes from `rust-toolchain.toml` (1.99.1, matching Rune); use rustup's `cargo` (`~/.cargo/bin` first on `PATH`).

```sh
scripts/fetch-corpus.sh                      # optional: the test PDFs, into corpus/
cargo build --release
target/release/reader-desktop corpus/attention.pdf corpus/progit.pdf   # the app, files open in tabs
target/release/derringer info corpus/attention.pdf --json                 # the CLI (docs/cli.md)
scripts/bundle-macos.sh                     # optional: a .app bundle in target/dist/
scripts/package-linux.sh install            # optional, Linux: binaries, desktop entry and icons in ~/.local
scripts/release-macos.sh                    # what a release ships, installers included, into dist/ (also release-linux.sh, release-windows.sh; docs/releasing.md)
```

**Linux** (Wayland or X11): linking needs `libxkbcommon-dev` (`sudo apt install libxkbcommon-dev`);
Wayland, X11, Vulkan and fontconfig are loaded at run time, so the binaries need only libc.
Without root, `apt-get download libxkbcommon-dev`, unpack it with `dpkg -x` and point
`LIBRARY_PATH` at its `usr/lib/x86_64-linux-gnu` after re-pointing its `libxkbcommon.so` link at
the system's `libxkbcommon.so.0`. `scripts/package-linux.sh deb`, `rpm` and `appimage` make packages.
On X11 the app also needs `libxkbcommon-x11-0` at run time (without it Rune panics at start).
Copying to the clipboard on GNOME goes through Xwayland (`docs/rune-gaps.md`).

The app restores the open tabs, each tab's page and zoom, on the next launch. Pages draw on the GPU (sharp while zooming, see `docs/gpu.md`); `READER_GPU=0` uses CPU tiles instead. Text in scanned pages and images is recognised in the background (Apple Vision on macOS; PP-OCR elsewhere, models via `crates/ocr/scripts/fetch-models.sh`) and then selects, copies and searches like any other text.

The keys below are macOS's. Windows and Linux have their own where their conventions differ (Redo Ctrl+Y and Find Next F3 on Windows; rotate Ctrl+← and Ctrl+→, the sidebar F9 and Go to Page Ctrl+L on Linux, as in Evince); `docs/design.md` (Keyboard shortcuts) lists every one. Settings ▸ Keyboard Shortcuts changes any command's.

| Keys | |
|---|---|
| ⌘O | Open (also drag files onto the window, or pass them as arguments) |
| ⌘W | Close tab |
| ⌘1…⌘8, ⌘9 | Go to tab, last tab |
| ⌃Tab, ⌃⇧Tab | Next, previous tab |
| ⌘F; Enter, ⇧Enter; ⌘G, ⇧⌘G | Find; next, previous hit |
| ⌥⌘G | Go to page (or click the page number) |
| ⌘[, ⌘] (Alt+←, Alt+→ on Linux and Windows); mouse buttons 4 and 5 | Back and Forward: to where you were before following a link (a click; links within the document), an outline entry, a search hit off screen (a run of ⌘G is one step), Go to Page or a thumbnail, the view as it was. Web and mail links open in the system's browser or mail app (the address shows while the pointer is over them); links to files don't |
| ⌘+, ⌘−, ⌘0, ⌥⌘0 | Zoom in, out, fit width, fit page (pinch and ⌘-scroll zoom too) |
| ⌘A, ⌘C; ⌥⌘C | Select all, copy (drag selects, double-click a word, triple-click a line); copy as Markdown |
| File ▸ Export ▸ Markdown…, Text… | The document (all, the page in view or a range) as Markdown, with its images in a folder beside it, or as plain text; `derringer export` from the command line (`docs/export.md`) |
| ⌥⌘1; ⌥⌘2, ⌥⌘3 | Sidebar; its pages, its outline (as Preview) |
| ⌘D; Return, ⌫, Tab, ⇧Tab | Bookmarks: add one for the view (titled with the selected text or the heading in view); in the Outline sidebar rename (also double-click), delete, indent, outdent the picked one, drag to reorder and nest; Bookmarks ▸ Set Bookmark to Current View, Generate Outline (from the contents pages' links, else the headings, shown for review before Use; `docs/outline.md`) |
| ←, →, ⌥←, ⌥→; ⌥-click; ⌘F in the outline | Outline: fold or unfold the picked entry (or click its arrow), everything below it with ⌥; Bookmarks ▸ Expand All, Collapse All; filter the outline as you type (matches marked, their parents shown), Return to the first match, Esc to clear |
| ⌘L, ⌘R; ⌫ | Rotate the selected pages (or the page in view) left, right; delete the selected pages. Thumbnails: click, ⌘-click, ⇧-click select, drag reorders, right-click for duplicate, insert and extract; drop a PDF on a page to insert it after; drop PNGs or JPEGs between pages to add them as pages (each sized to its image, the image unchanged; the line shows where) |
| ⇧⌘A | Markup: highlight, underline or strike through selected text (recognised text too), notes, ink, rectangles, arrows; Select picks an annotation to move, recolour, retext (notes) or delete (⌫); Redact marks areas (or the current search hit, or all of them) and Apply Redactions removes what's under them, checked by extracting the text again; Edit Text changes a line's text where it stands (in its own font where the embedded subset has the glyphs, else in a matching standard font, which it says before anything changes; no reflow); Sign places a signature (drawn, typed or from a picture, kept on this computer for reuse; also Edit ▸ Sign… and the tools row): click where it goes, drag to move it, drag a corner to resize it; Select also picks the page's own images: drag to move, a corner resizes, ⌫ removes (one clipped with other drawing can only be removed; a pill says so); Esc puts the tool down, then leaves |
| Edit ▸ Add Image… | Add a PNG or JPEG to the page in view, or drop one on a page where it should go (the page is ringed while it's over it); it's picked in markup's Select: drag to move it, drag a corner to resize it, ⌫ removes it. Drawn into the page itself, so it prints and stays put in every reader. Images dropped on an empty window make a new, untitled document, a page each (⌘S asks where to save it) |
| Tab, ⇧Tab | Forms: the next or previous field (click a field to fill it: type in text fields, Space or a click flips check boxes and picks radio buttons, combo and list boxes open their options); ⌘S saves the values as an update appended to the file |
| ⌘Z, ⇧⌘Z | Undo, redo |
| ⌘S, ⇧⌘S | Save (an incremental update where the save policy allows), Save As |
| File and Edit menus (the titlebar's ≡ off macOS) | Stamp… (a watermark or a stamp at an edge) and Number Pages… (page or Bates numbers), with a preview, also in the thumbnails' menu; Reduce File Size… (lossless, or with images scaled down; the saving shown, then Save Copy…); Encrypt… (on an encrypted file: change or remove its password; encrypted files ask for their password when opened); Properties… (title, author, subject, keywords) |
| Space, ⇧Space, PageUp/Down, arrows, Home, End, ⌘↑, ⌘↓ | Move through the document; the first and last page |
| Space-drag, middle-drag; ⇧-wheel | Pan a page wider than the window; scroll sideways |
