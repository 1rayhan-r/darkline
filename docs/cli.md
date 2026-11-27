# Command line

`ossuary` (crate `reader-cli`, `apps/cli`) is the headless way to work with PDFs. It uses
only `reader-core` (no Rune, no GPU), so it builds and runs on servers. It is built for
scripts and agents first.

```sh
cargo build --release -p reader-cli
target/release/ossuary --help
```

## Commands

| Command | What it does |
|---|---|
| `info FILE` | Page count, page sizes, metadata, outline, and per page whether it has text, is image-only (a scan), is graphics, or is empty. `--no-analysis` skips interpreting pages. |
| `text FILE` | Text per page in reading order. `--detail lines` or `words` adds boxes (with `--json`). |
| `render FILE` | Pages or a region to PNG: `--scale`, `--dpi` or `--width`; `--region x,y,w,h` in points; `-o page-{page}.png` (default), or `-o -` for one PNG on stdout. |
| `search FILE QUERY` | Hits with page, matched text, context and highlight rectangles. `--case-sensitive`, `--whole-word`, `--context N`, `--max-hits N`. |
| `ocr FILE` | Recognise text in scanned pages and images (pages without text, images of about an inch or more): words with quads and confidence, per page as JSON Lines. `--force` recognises every page whole. |

`text` and `search` take `--ocr off|auto|force` (default `off`): `auto` recognises what `ocr`
would and merges it with the PDF's own text (duplicates dropped, blocks in reading order,
hyphenation joined); `force` recognises every selected page whole. OCR lines in `text --json
--detail lines` carry `"ocr": true`. Recognition options, shared by all three: `--lang en,de`
(BCP-47 hints; default automatic), `--fast`, `--dpi 300`, `--engine vision|paddle`,
`--models DIR` (PP-OCR models; default `$READER_OCR_MODELS` or `~/.cache/reader-ocr/models`,
fetched by `crates/ocr/scripts/fetch-models.sh`). On macOS the default engine is Apple Vision
and needs no models.

`reader.ocr/1`, one line per page: `page`, `width`, `height`, `engine`, `ms`, `regions`
(`[{rect, whole_page}]`, what was recognised; empty when the page needed nothing), `word_count`,
`text` (copy text, hyphenation joined), and `lines`: `{text, bbox, block, rtl?, hyphenated?,
words: [{text, quad, confidence}]}`. Quads are in page space with corners in reading order.
Output is deterministic for one engine on one machine; different engines (Vision vs PP-OCR)
give different results.

```sh
ossuary ocr scan.pdf -p 12 --json
ossuary text scan.pdf --ocr auto > scan.txt
ossuary search scan.pdf "national glory" --ocr auto --json
```

Planned (a dedicated CLI agent extends this): `split`, `merge`, `images` (extract), `diff`,
`outline`, `annotations`, a disk cache for OCR results.

## Conventions every command follows

- **Input:** a path, or `-` to read the PDF from stdin. `--password` (or `READER_PDF_PASSWORD`)
  for encrypted files. Never prompts.
- **Pages:** `-p/--pages` takes 1-based ranges: `1-5,9`, `3-` (to the end), `-2` (first two),
  `last`, `all` (default), `5-3` (reversed). Duplicates are dropped; order is kept.
- **Output:** human-readable by default; `--json` gives machine output on stdout. Commands that
  produce one record per page (`text`) print JSON Lines, one page per line; the others print one
  JSON document. Numbers in page space are rounded to 0.01 pt. Output is deterministic: the
  same file and flags give the same bytes (per-page work runs in parallel but prints in order;
  `--threads` sets the worker count).
- **Coordinates:** page space, in points, origin at the top-left of the page as displayed
  (after rotation and the crop box), y down. Boxes are `[x0, y0, x1, y1]`; quads are four
  `[x, y]` corners: top-left, top-right, bottom-right, bottom-left of the text.
- **Schemas:** every JSON object has `"schema": "reader.<name>/<version>"` (`reader.info/1`,
  `reader.text/1`, `reader.search/1`, `reader.render/1`, `reader.ocr/1`, `reader.error/1`). Fields are only
  added within a version; removing or changing one bumps the version.
- **Errors:** non-zero exit and, with `--json`, one JSON object on stderr:
  `{"schema":"reader.error/1","error":{"code":"page_out_of_range","message":"..."}}`.

| Exit | Codes |
|---:|---|
| 0 | success (also when stdout's reader goes away, as with `| head`) |
| 2 | `invalid_argument`, `page_out_of_range` (and clap's usage errors) |
| 3 | `io` |
| 4 | `invalid_pdf` |
| 5 | `encrypted` |
| 6 | `render_failed`, `unsupported`, `cancelled` |

## Adding a command

Add a module under `apps/cli/src/cmd/` with an `Args` struct that flattens `Common` (file,
`--pages`, `--json`, `--password`, `--threads`), a `run` that returns `Result<(), Fail>`, and a
schema name for its JSON. Put PDF logic in `reader-core`, not in the command.

## The desktop app, headless

The desktop app runs headless through Rune's agent tooling (release builds include it):

```sh
B=target/release/reader-desktop
$B --snap out.png --size 1180x860 --scale 2 --settle file.pdf          # render the app view to PNG
$B --script steps.json --snap out.png --at 1.0 file.pdf a.pdf          # drive it, then snapshot
$B --script steps.json --tree tree.json --at 1.0 file.pdf              # the element tree as JSON
```

Scripts are Rune's: `{"events":[{"t":0.1,"type":"key","name":"f","cmd":true},{"t":0.2,"type":"type","text":"query"},{"t":0.4,"type":"wheel","dy":-600,"x":600,"y":400},{"t":0.6,"type":"drag","x":250,"y":530,"dx":340,"dy":40,"dur":0.3}]}`.
Headless runs open only the files they are given and leave the saved session alone (set
`OSSUARY_SESSION=1` with `RUNE_DIRS_ROOT=<dir>` to test restore); `OSSUARY_TRACE=1` prints
timings, the tiles shown, and copied text to stderr. A snapshot waits for the visible page's
renders, so it shows finished pages.
