# Command line

`derringer` (crate `reader-cli`, `apps/cli`) is the headless way to work with PDFs: inspect,
extract, search, render, OCR, diff and rewrite them. It is built for scripts and agents first:
every command has versioned JSON output with a JSON Schema, stable error codes with hints,
deterministic output, many files per call, a batch mode and an MCP server. It uses
`reader-core` (reading, rendering, text) and `reader-ops` (structure reports, writing), and no
Rune or GPU, so it builds and runs on servers (Linux and macOS).

```sh
cargo build --release -p reader-cli
target/release/derringer --help
target/release/derringer commands --json      # every command, flag and output schema
```

## For agents: start here

- `derringer commands --json` describes every command: its flags (name, kind, default, choices,
  help), whether it writes files, whether it streams JSON Lines, and its output schemas. It is
  generated from the same definitions the parser uses, so it is always current.
- `derringer schema info` prints the JSON Schema of a command's output (`schema --all` prints all
  of them). Schemas are generated from the output types.
- `--json` on any command gives machine output. Per-page commands (`text`, `words`, `chars`,
  `ocr`, `grep`) print JSON Lines, one record per page (or match); the others print one JSON
  document per input file.
- `derringer batch` runs many commands in one process (JSON Lines in, JSON Lines out), with
  documents opened once and shared. 200 `info` calls take 41 ms instead of 450 ms.
- `derringer mcp` serves every command as a Model Context Protocol tool over stdio.
- Writing commands never overwrite an input unless you pass `--in-place`, write atomically,
  re-open what they wrote before reporting success, and take `--dry-run`.

## Commands

### Inspect

| Command | What it gives | Schema |
|---|---|---|
| `info FILE...` | Page count, page sizes and rotation, metadata, outline, PDF version, and a structure summary: file size, object count, linearized, incremental updates, tagged, page labels, JavaScript, XMP and PDF/A claim, page layout, page mode and reading direction, counts of fonts, images, annotations (by type), links, form fields (XFA), signatures, attachments and layers, and security (method, revision, key size, permissions). Per page: what it is made of (`text`, `image_only` = a scan, `graphics`, `empty`), characters, images, image coverage, annotations. `--no-analysis` skips interpreting pages; `--no-structure` skips the summary. | `reader.info/1` |
| `outline FILE...` | Bookmarks as a tree: title, target page, action (URI, other file, named action), open, bold, italic, colour. `--flat` gives a list with `level`. | `reader.outline/1` |
| `outline get FILE...` | The outline in the form `outline set` takes: `title`, 1-based `page` with `top` (and `left`, `zoom`) in page space, `uri`, `action` (`Named`, `Launch`, `GoToR`...), `open`, `id` (the entry's object), `children`. | `reader.bookmarks/1` |
| `links FILE...` | Link annotations: area, kind (`goto`, `uri`, `goto_remote`, `launch`, `named`, `javascript`...), target page and point, URI, and the text under the link. | `reader.links/1` |
| `annotations FILE...` | Every annotation: type, area, contents, author, subject, modified date, flags, colour, quads, action, form field name, the text under highlights, and the raw dictionary as JSON. `--type Highlight,Text`, `--markup-only`, `--no-raw`. | `reader.annotations/1` |
| `forms FILE...` | Form fields: full name, type (`text`, `checkbox`, `radio`, `button`, `combo`, `list`, `signature`), value, default, checked, options, label, flags, max length, signed, and each widget's page and area. `--filled` keeps fields with a value. | `reader.forms/1` |
| `attachments FILE...` | Embedded files (the document's list and file attachment annotations): name, size, MIME type, dates, relationship. `--extract DIR` saves them; `--index N --stdout` writes one to stdout. | `reader.attachments/1` |
| `fonts FILE...` | Fonts: name, subset, type (and CID type), embedded format or standard-14, encoding, ToUnicode, pages. | `reader.fonts/1` |
| `images FILE...` | Images as drawn: each image once (id, size, bits, colour space, filters, stored bytes, masks) with its pages, plus every placement (page-space box, corner quad, effective DPI). `--extract DIR --format original|png` saves them (JPEG and JPEG 2000 as stored, others decoded to PNG). `--no-placements` lists from resources without interpreting pages. `--min-size PX`. | `reader.images/1` |
| `layers FILE...` | Optional content groups: name, visible by default, locked, intent, print/export usage, pages that use them. | `reader.layers/1` |

### Text

| Command | What it gives | Schema |
|---|---|---|
| `text FILE...` | Text per page in reading order. `--format plain` (pages separated by form feeds; a word broken by a hyphen at a line's end is joined on its first line), `markdown` (`export --to md` with `<!-- page N -->` before each page, no images), `json` (= `--json`, the text as the page has it; `--detail lines|words` adds boxes and quads), `hocr` (HTML with line and word boxes in points). `--layout` keeps columns and indentation with spaces. `--ocr auto|force` adds recognised text. | `reader.text/1` per page |
| `export FILE... --to md\|txt` | The document as Markdown (CommonMark with GFM tables and footnotes: headings, paragraphs joined across pages, lists, fenced code, ruled and borderless tables, figures and captions, bold, italic, links) or plain text (`--text-mode paragraphs` (default), `lines` as on the page, `layout`; `--page-breaks ff`). `-o OUT` (a folder with several inputs; stdout without it), `-p`, `--images dir\|none` (figures saved in `NAME_images/` beside the output, the default with `-o`; `--images-dir DIR`), `--page-markers`, `--front-matter`, `--keep-furniture` (running heads, feet, page numbers), `--tables auto\|lattice\|stream\|none`, `--ocr auto\|force`. `--json` reports what was found (blocks by kind, tables with their method, images, heading source, OCR pages, pages without text, unmapped glyphs, ms), with the text in `content` when there's no `-o`. `docs/export.md`. | `reader.export/1` per file |
| `words FILE...` | Words with box, quad and line index, per page (TSV without `--json`). | `reader.words/1` per page |
| `chars FILE...` | Characters with box, quad and font size, per page. `--spaces` includes inserted spaces. | `reader.chars/1` per page |
| `search FILE QUERY` | Hits with page, matched text, context and highlight rectangles. Whitespace in the query matches any whitespace, across line breaks. `--regex` (Rust syntax), `--case-sensitive`, `--whole-word`, `--context N`, `--max-hits N`, `--ocr`. | `reader.search/1` |
| `grep PATTERN FILE...` | grep over many PDFs: `FILE:PAGE:LINE:text`, or JSON Lines with match spans and rectangles. Regex by default; `-F`, `-i`, `-w`, `-c`, `-l`, `-m N`. Exit 1 when nothing matches. | `reader.grep/1` per match |
| `ocr FILE...` | Recognised words with quads and confidence for scanned pages and images (see OCR below). | `reader.ocr/1` per page |
| `textdiff A B` | Line diff of two documents' text across all pages (inserted pages don't shift the rest), with page and line numbers on both sides. Whitespace runs count as one unless `--exact`; `-i`. Exit 1 when they differ. | `reader.textdiff/1` |

### Render

| Command | What it gives | Schema |
|---|---|---|
| `render FILE...` | Pages or a region (`--region x,y,w,h`, alias `--crop`) to PNG or JPEG (by extension or `--format`, `--quality`): `--scale`, `--dpi`, `--width`, `--height` or `--thumbnail PX`; `--background white|transparent|#rrggbb`; `-o 'page-{page}.png'` (`{stem}` for many files), `-o -` for stdout; `--sheet sheet.png --columns N` composes a contact sheet (tile positions in the JSON). | `reader.render/1` |
| `print FILE -o JOB.pdf` | The print-ready PDF a print job sends (see `docs/decisions.md`, Printing): `-p` pages in order or `--current N`, `--page-set odd|even`, `--reverse`; `--no-markups` (form values and stamps still print); `--paper a4|letter|…|WxH` lays each page on the paper (`--landscape`, `--margins PT` or `l,t,r,b`, `--scale shrink|fit|actual|N%`, `--no-auto-rotate`); `--as-image [DPI]` (300). Annotations print by their Print flag, form values are drawn, nothing interactive is left. Print it with `lp JOB.pdf`. | `reader.write/1` (details: the print report) |
| `diff A B` | With `--json`, the change list (`reader.diff/2`): text aligned line by line across the whole documents (inserted pages and reflowed paragraphs shift nothing), then words inside the changed stretches; moved blocks; pages inserted, deleted or moved whole; pages with little text (scans, drawings) compared by their pixels at 72 dpi with a one-pixel tolerance; form values, and annotations with `--annotations`. Each change: `kind` (insert, delete, change, move), `on` (text, page, graphic, form, annotation), the page of B it shows at, and on each side its pages, character ranges, rectangles and text. `pages` pairs the pages side by side; `--anchors` adds matched lines for keeping two views level. `-i`, `--ignore-punctuation`, `--no-graphics`, `--no-forms`. Without `--json`, or with `--schema 1` (`reader.diff/1`), the visual diff: each page pair rendered at `--dpi` and compared; changed regions as page-space boxes with pixel counts, `-o 'diff-{page}.png'` writes diff images (red only in A, green only in B, orange changed, blue boxes). `--threshold`, `--min-pixels`, `--pages-b`. Exit 1 when they differ. | `reader.diff/2`, `reader.diff/1` |

### Transform (write new PDFs)

| Command | What it does |
|---|---|
| `split FILE` | `--every N` (default 1), `--at 5,10` (new file at each page), or `--ranges '1-3;4,6;7-'`. `-o '{stem}-{n}.pdf'` (`{n}` zero-padded, `{start}`, `{end}`). Parts are written in parallel. |
| `merge FILE[:PAGES]... -o OUT` | Join files or page ranges (`a.pdf:1-3`, `b.pdf:last`). `--outline keep|files|none`, `--no-forms`, `--no-attachments`. Form fields with clashing names are renamed (`name_2`). |
| `pages FILE -o OUT` | Select, reorder and duplicate (`-p 3,1,1,2-`), `--delete 4-5`, `--reverse`, `--rotate 90` (`--rotate-pages`). |
| `rotate FILE...` | `-d 90` (multiples of 90, negative is counter-clockwise), `--absolute`, `-p`. In place: everything else stays as it was. |
| `crop FILE...` | Set the crop box: `--box x,y,w,h` (page space), `--margins t,r,b,l`, or `--auto` (content bounds found by rendering, `--padding`); `--reset` removes it (the whole media box shows again). Cropping hides; `redact` removes. |
| `resize FILE...` | Put pages on other paper: `--size a4` (a3, a5, b5, letter, legal, tabloid) or `WxH` with a unit (`210x297mm`, `8.5x11in`, points without one); each page keeps its orientation. The content is scaled to fit, or kept at its size and centred with `--center`, by a `cm` around the page's content streams (never re-encoded); annotations move with it. `-p` picks pages. |
| `repair FILE -o OUT` | Write a damaged file's repaired copy, as the viewer reads it: a full rewrite, checked to read without repairs and to hold every page (with the same content) and form field before it replaces anything (`--in-place` replaces FILE atomically, and writes nothing for a sound file). `--check` only reports and writes nothing; exit 1 when the file is damaged. The report (`reader.repair/1`): `damaged`, `repairs` (`kind`: `xref_rebuilt`, `truncated`, `stream_length`, `page_tree`, `object_stream`; `count`; `description`), `objects_recovered`, `objects_lost` (referred to but unreadable), `pages_claimed` (the page tree's /Count), `pages_found`, and `output` (`path`, `bytes`, `pages`). `info` gives `repaired` and the same `repairs` list. |
| `compress FILE...` | Lossless: drop unreachable objects, merge identical streams and font dictionaries, recompress Flate streams at the best level, pack objects into object streams. `--images`: also downsample images drawn above `--max-dpi` (150) and re-encode as JPEG at `--quality` (75), each kept only if 10% smaller. Reports savings; writes the input unchanged if the result isn't smaller (`--force` keeps it). |
| `optimize FILE...` | Lossless compression. `--linearize` is not supported (see decisions). |
| `outline set FILE... --from TREE.json` | Replace the outline with a JSON tree (`reader.bookmarks/1`, as `outline get` prints it, or its `entries`; `-` reads stdin). An entry with `page` goes there, one with `uri` opens it, and one with the `id` `get` printed keeps that entry's own target (a named destination, an action) and colour and style while its page and top are unchanged. `[]` removes the outline. A new tree of objects, appended by an incremental save. |
| `outline generate FILE...` | Make an outline from the contents pages' links or from the headings: `--from toc` takes the links on the contents pages near the front (each entry titled with the text under its link, leaders and page number off, nested by its numbering or its indent), `--from headings` the tagged structure's `H1`-`H6` when there are some, else lines set larger or bolder than the text, numbered like "2.1" (their depth), not repeated as running heads, not on a contents page; `--from auto` (the default) the contents pages when they clearly list the document (eight entries or more, to six pages or more), else the headings. Without `-o` or `--in-place` it prints the tree for review (`reader.bookmarks/1` with `source`: `toc`, `tagged` or `text`, ready for `outline set`); with them it writes it. `--replace` replaces an outline the document has. Measured against the outlines of attention, progit, pdf_reference and pdf32000 in `docs/outline.md`. |
| `decrypt FILE... --password PW` | Remove encryption. |
| `encrypt FILE...` | AES-256 (default), `--method aes128|rc4`; `--user-password`, `--owner-password` (or `READER_USER_PASSWORD`, `READER_OWNER_PASSWORD`); `--allow all|none|print,print-hq,modify,copy,annotate,fill,accessibility,assemble`. |
| `metadata get FILE...` / `metadata set FILE...` | Read (`reader.metadata/1`, `--xmp` includes the XMP packet) or change the info dictionary: `--title`, `--author`, `--subject`, `--keywords`, `--creator`, `--producer`, `--creation-date`, `--modification-date` (ISO 8601 or `now`), `--set Key=Value`, `--unset Key`, `--clear`, `--strip-xmp`. |
| `stamp FILE...` (alias `watermark`) | Text on pages: `--text 'DRAFT {page}/{pages}'`, `--position` (9 places), `--size`, `--font helvetica|helvetica-bold|courier|courier-bold`, `--color`, `--opacity`, `--rotate`, `--margin`, `--offset`, `--under`, `--diagonal` (a large light watermark). Placed in page space, so it sits right on rotated pages. Latin-1 text. |
| `number FILE...` | Page numbers (`--format 'Page {n} of {pages}'`, `--start`) or Bates numbers (`--bates ACME- --digits 6`, counting on across all input files), with the same look options as `stamp`. |
| `images-to-pdf IMAGE... -o OUT` | One page per JPEG (embedded as is) or PNG (lossless, alpha as a soft mask). `--page-size fit|a4|letter|legal|a3|a5|WxH`, `--dpi`, `--margin`, `--landscape`. |
| `edit-image FILE... -p PAGE -i N` | Move or resize (`--to x,y,w,h`, page space; the image's bounding box) or `--remove` the N-th image the page draws (the order `images --json` lists the page's placements), by changing that one paint in the content: the image itself isn't written again, other pages and other uses of it are untouched (inside a form, on a page-local copy of the form). An image clipped together with other drawing can be removed but not moved; a clip around it limits where it can go. Saved as an update. |
| `from-images OUT IMAGE...` | One page per JPEG (embedded byte for byte) or PNG (lossless, alpha kept), each page the image's size at the resolution its file records, else 72 dpi, between an inch and 200 inches on its long side: the pages the desktop app makes from dropped images. |
| `redact FILE -o OUT` | **Experimental.** `--area PAGE:x,y,w,h`, `--text TEXT`, `--regex PATTERN` (repeatable). Removes the glyphs under each area from the content streams (text around them keeps its position), paints over image pixels, removes inline images and annotations touching an area, and draws a `--fill` box. Then it extracts the text of the result again; if any character remains in an area or any search still matches, it fails with `redaction_incomplete` and writes nothing (`--allow-incomplete` overrides). |

Writing commands print `reader.write/1`: `inputs`, `outputs` (`path`, `bytes`, `pages`,
`source_pages`, `mode` (`incremental` or `rewrite`), `reason`, `signatures`), `dry_run`, command `details` (savings for `compress`, boxes for `crop` and
`stamp`, what `redact` removed and its verification, the resulting metadata) and
`warnings` (what could not be carried over, such as XFA data or the structure tree).

**How files are saved.** Inputs are read lazily from the memory-mapped file and stream data is
copied as stored, so memory follows what the output needs, not the input's size. In-place edits
(`--in-place` with `rotate`, `crop`, `resize`, `metadata set`, `stamp`, `number`) append an
incremental update with only the changed objects: instant on a 1 GB file. `--rewrite` writes the
whole file instead; `--incremental` appends even when writing a new file. Edits that remove data
(`redact`, `encrypt`, `decrypt`, removing metadata or pages) always rewrite, so the removed
bytes are gone, and `--incremental` is refused for them. Signed documents are saved
incrementally so their signatures stay valid. A file with 10 update sections, or 25% replaced
objects, is compacted. The full policy is in `docs/decisions.md`.

Commands that rewrite files one by one (`rotate`, `crop`, `compress`, `optimize`, `decrypt`,
`encrypt`, `metadata set`, `stamp`, `number`) take several files with `--in-place` or an
`-o` containing `{stem}` (`-o 'out/{stem}.pdf'`).

What carries over when pages are copied (`split`, `merge`, `pages`): page content and
resources, inherited attributes, annotations (links whose target page is left out are dropped),
named destinations (made explicit), the outline (entries for left-out pages give way to their
children), form fields with widgets on kept pages, layers, attachments, the info dictionary,
XMP, viewer preferences. The structure tree (tags), page labels, JavaScript and XFA data are
not carried over, and the report says so. Encrypted inputs are decrypted with `--password`;
outputs are not encrypted (run `encrypt` afterwards).

### Agent tools

| Command | What it does |
|---|---|
| `commands` | Every command (`--json`: `reader.commands/1`, with flags, categories, outputs and exit codes). |
| `schema NAME` | JSON Schema of a command's output or a schema (`schema info`, `schema reader.write/1`, `schema --all`). |
| `batch` | Jobs as JSON Lines on stdin: `{"id": "a", "args": ["info", "x.pdf"]}`, `{"id": 2, "command": "text", "args": ["x.pdf", "-p", "1"]}` or a bare argument array. `--json` is added unless `"json": false`. Results stream as `reader.batch/1`: `id`, `exit`, `ok`, `records` (the command's JSON output, one value per line), `stdout` (text output), `stdout_base64` (binary), `error` (`reader.error/1`), `stderr`, `ms`. In input order (`--unordered` for completion order); `--jobs N`; `--fail-fast`. Opened documents are cached across jobs. |
| `mcp` | MCP over stdio (JSON-RPC 2.0, one message per line): `initialize`, `tools/list` (one tool per command; the input schema comes from the command's flags), `tools/call` (runs the command with `--json`; `structuredContent` holds a single JSON document, images come back as image content). Calls run concurrently. |

```sh
derringer info report.pdf --json
derringer text report.pdf -p 1-3 --format markdown
derringer export report.pdf --to md -o report.md --json
derringer search report.pdf 'net income' --json
derringer grep -i 'invoice (no|number)' 'invoices/*.pdf' --json
derringer images scan.pdf --extract imgs/ --format png --json
derringer render report.pdf -p 1 --dpi 150 -o page1.png
derringer diff v1.pdf v2.pdf -o 'diff-{page}.png' --json
derringer split book.pdf --at 12,40 -o 'chapter-{n}.pdf'
derringer merge cover.pdf body.pdf:2- appendix.pdf -o out.pdf --outline files
derringer compress big.pdf --images --max-dpi 150 -o small.pdf --json
derringer redact contract.pdf --regex '\d{3}-\d{2}-\d{4}' -o redacted.pdf --json
printf '%s\n' '["info","a.pdf"]' '["text","b.pdf","-p","1"]' | derringer batch
```

### OCR

`text`, `words` and `search` take `--ocr off|auto|force` (default `off`): `auto` recognises what
`ocr` would (pages without text, images of about an inch or more) and merges it with the PDF's
own text (duplicates dropped, blocks in reading order, hyphenation joined); `force` recognises
every selected page whole. OCR lines in `text --json --detail lines` carry `"ocr": true`.
Recognition options: `--lang en,de` (BCP-47 hints; default automatic), `--fast`, `--dpi 300`,
`--engine vision|paddle`, `--models DIR` (PP-OCR models; default `$READER_OCR_MODELS` or
`~/.cache/reader-ocr/models`, fetched by `crates/ocr/scripts/fetch-models.sh`).

`reader.ocr/1`, one line per page: `page`, `width`, `height`, `engine`, `ms`, `regions`
(`[{rect, whole_page}]`, what was recognised; empty when the page needed nothing), `word_count`,
`text` (copy text, hyphenation joined), and `lines`: `{text, bbox, block, rtl?, hyphenated?,
words: [{text, quad, confidence}]}`. Output is deterministic for one engine on one machine.

**macOS vs Linux:** on macOS the default engine is Apple Vision (no models needed); on Linux it
is PP-OCR (run `crates/ocr/scripts/fetch-models.sh` once; about 47 MB). The engines give
different results, and `engine` in the output says which ran.

## Conventions every command follows

- **Input:** paths, quoted globs (`'docs/*.pdf'`, expanded and sorted by the CLI), directories
  (their PDFs, sorted), or `-` for stdin. `--password` (or `READER_PDF_PASSWORD`) for encrypted
  files. Never prompts.
- **Many files:** each input gives its own JSON document (one per line); every record has
  `file`. A file that fails is reported on stderr (with `file` in the error) and the others still
  run; the exit status is the first failure's.
- **Pages:** `-p/--pages` takes 1-based ranges: `1-5,9`, `3-` (to the end), `-2` (first two),
  `last`, `odd`, `even`, `all` (default), `5-3` (reversed). Duplicates are dropped except in
  `pages` and `merge`, where they duplicate pages; order is kept.
- **Output:** human-readable by default; `--json` gives machine output on stdout. Numbers in page
  space are rounded to 0.01 pt. Output is deterministic: the same files and flags give the same
  bytes (work runs in parallel but prints in order). `--threads N` sets the workers (0: one per
  core). `--quiet` drops notes and warnings on stderr. `--json` and `--quiet` go before or after
  the command name.
- **Coordinates:** page space, in points, origin at the top-left of the page as displayed (after
  rotation and the crop box), y down. Boxes are `[x0, y0, x1, y1]`; quads are four `[x, y]`
  corners: top-left, top-right, bottom-right, bottom-left.
- **Schemas:** every JSON object has `"schema": "reader.<name>/<version>"`. Fields are only added
  within a version; removing or changing one bumps the version. `derringer schema --all` lists them:
  `info`, `outline`, `links`, `annotations`, `forms`, `attachments`, `fonts`, `layers`, `images`,
  `text`, `words`, `chars`, `search`, `grep`, `ocr`, `render`, `diff`, `textdiff`, `write`,
  `metadata`, `batch`, `commands`, `error`.
- **Writes:** never over an input unless `--in-place` (`would_overwrite_input` otherwise); written
  to a temporary file in the target directory, synced, then renamed; re-opened and its page
  count checked before success is reported; `--dry-run` does the work and reports without
  writing; `-o -` writes the PDF to stdout (the report then goes to stderr).
- **Errors:** non-zero exit and, with `--json`, one JSON object on stderr:
  `{"schema":"reader.error/1","error":{"code":"page_out_of_range","message":"...","hint":"...","file":"..."}}`.
  `hint` says what to do instead when there is something to say.

| Exit | Codes |
|---:|---|
| 0 | success (also when stdout's reader goes away, as with `\| head`) |
| 1 | `grep` found nothing; `diff` and `textdiff` found differences (their output is still printed); `repair --check` found damage |
| 2 | `invalid_argument`, `page_out_of_range`, `would_overwrite_input` (and usage errors) |
| 3 | `io` |
| 4 | `invalid_pdf` |
| 5 | `encrypted` |
| 6 | `render_failed`, `unsupported`, `cancelled`, `write_failed`, `redaction_incomplete` |

## Speed

`scripts/cli-bench.sh` measures every command (hyperfine, perf profile, one process per run).
Linux, AMD Ryzen 9 9950X3D (16 cores, 32 threads), Ubuntu 26.04, 2026-11-27; the machine was
shared with other builds (load 10–15), so treat small differences as noise. Files from
`corpus/` (`docs/corpus.md`).

| Command | Mean | σ (ms) |
|---|---:|---:|
| --version | 0.7 ms | 0.1 |
| info f1040.pdf --no-analysis --no-structure | 1.0 ms | 0.1 |
| info f1040.pdf (2 pages, full) | 4.4 ms | 0.3 |
| info attention.pdf (15 pages, full) | 9.7 ms | 0.5 |
| info pdf_reference (1310 pages, full) | 181.5 ms | 7.9 |
| info pdf_reference --no-analysis | 117.5 ms | 4.0 |
| text pdf_reference (1310 pages) | 90.0 ms | 1.3 |
| text book_postgresql (3120 pages) | 148.9 ms | 2.0 |
| text pdf_reference --format markdown | 164.9 ms | 4.3 |
| export pdf_reference --to md (1310 pages; 2026-11-28, `scripts/export-eval.sh`) | 580 ms | |
| text pdf_reference --layout | 104.4 ms | 5.0 |
| words pdf_reference --json | 182.9 ms | 3.6 |
| search pdf_reference 'cross-reference' | 87.2 ms | 4.4 |
| grep -i 'xref' over 3 files (4,100 pages) | 230.6 ms | 1.3 |
| fonts pdf_reference | 69.1 ms | 2.0 |
| images pdf_reference (placements) | 90.2 ms | 2.3 |
| images --no-placements pdf_reference | 69.2 ms | 4.2 |
| annotations pdf_reference | 210.0 ms | 34.6 |
| links pdf_reference | 290.9 ms | 19.1 |
| outline pdf_reference | 87.4 ms | 19.3 |
| forms f1040 | 1.6 ms | 0.2 |
| layers map_sf_north | 1.4 ms | 0.1 |
| render map_sf_north p1 at 2x (PNG) | 227.5 ms | 30.4 |
| render attention, 15 pages at 2x | 85.3 ms | 8.9 |
| render pdf_reference contact sheet (1310 thumbs) | 263.2 ms | 13.5 |
| ocr scan p1 (PP-OCR / Vision) | 539.6 ms | 26.3 |
| diff attention vs stamped | 74.0 ms | 5.0 |
| textdiff pdf_reference vs itself | 220.5 ms | 2.2 |
| batch: 200 x info f1040 in one process | 42.3 ms | |
| the same as 200 processes | 472.7 ms | |

### Writing: memory and time against qpdf

`scripts/write-bench.sh`: one run after a warm-up, wall time and peak RSS (`/usr/bin/time`),
same machine, load 2–4. `scan_1gb` is 48 copies of `scan_300dpi_imageonly.pdf` joined
(1.03 GB, 1920 pages; the script says how to make it). Before: the lopdf writer (whole document
in memory). After: the streaming writer. qpdf 12.4.2 doing the same work: `--split-pages`,
`--pages`, `--rotate`, `--recompress-flate --object-streams=generate`, `--encrypt ... 256`,
`--decrypt`, `--linearize`. Rows writing to a new file (`-o`) are rewrites; `in place` rows
are incremental updates.

| Operation | Before (lopdf) | After (streaming) | qpdf |
|---|---:|---:|---:|
| pdf_reference_1-7: split every 100 pages | 0.50 s / 1246 MB | 0.15 s / 148 MB | 1.46 s / 615 MB |
| pdf_reference_1-7: pages, reversed | 0.74 s / 1075 MB | 0.25 s / 89 MB | 1.80 s / 533 MB |
| pdf_reference_1-7: merge with itself | 1.39 s / 2076 MB | 0.46 s / 155 MB | 1.76 s / 809 MB |
| pdf_reference_1-7: rotate all pages | 0.66 s / 884 MB | 0.46 s / 118 MB | 1.74 s / 533 MB |
| pdf_reference_1-7: rotate page 1, in place | 0.66 s / 928 MB | 0.04 s / 68 MB | – |
| pdf_reference_1-7: crop all pages | 0.67 s / 885 MB | 0.46 s / 119 MB | – |
| pdf_reference_1-7: metadata set title | 0.68 s / 882 MB | 0.43 s / 119 MB | – |
| pdf_reference_1-7: stamp all pages | 0.69 s / 888 MB | 0.46 s / 122 MB | – |
| pdf_reference_1-7: number --bates | 0.68 s / 890 MB | 0.49 s / 122 MB | – |
| pdf_reference_1-7: compress (lossless) | 1.95 s / 1447 MB | 1.09 s / 176 MB | 2.56 s / 532 MB |
| pdf_reference_1-7: encrypt AES-256 | 0.88 s / 915 MB | 0.53 s / 122 MB | 1.85 s / 532 MB |
| pdf_reference_1-7: decrypt | 1.07 s / 921 MB | 0.43 s / 118 MB | 1.89 s / 533 MB |
| pdf_reference_1-7: redact one word on page 3 | 2.03 s / 1461 MB | 0.56 s / 158 MB | – |
| pdf_reference_1-7: linearize | unsupported | unsupported | 2.34 s / 547 MB |
| book_postgresql17_A4: split every 100 pages | 0.11 s / 262 MB | 0.14 s / 48 MB | 1.36 s / 120 MB |
| book_postgresql17_A4: pages, reversed | 0.31 s / 363 MB | 0.24 s / 47 MB | 1.40 s / 130 MB |
| book_postgresql17_A4: merge with itself | 0.59 s / 682 MB | 0.47 s / 85 MB | 1.84 s / 362 MB |
| book_postgresql17_A4: rotate all pages | 0.13 s / 186 MB | 0.19 s / 43 MB | 0.34 s / 124 MB |
| book_postgresql17_A4: rotate page 1, in place | 0.13 s / 185 MB | 0.01 s / 37 MB | – |
| book_postgresql17_A4: crop all pages | 0.14 s / 190 MB | 0.29 s / 44 MB | – |
| book_postgresql17_A4: metadata set title | 0.12 s / 186 MB | 0.08 s / 40 MB | – |
| book_postgresql17_A4: stamp all pages | 8.25 s / 202 MB | 0.22 s / 52 MB | – |
| book_postgresql17_A4: number --bates | 4.36 s / 200 MB | 0.22 s / 51 MB | – |
| book_postgresql17_A4: compress (lossless) | 0.30 s / 297 MB | 0.18 s / 66 MB | 0.97 s / 123 MB |
| book_postgresql17_A4: encrypt AES-256 | 0.20 s / 195 MB | 0.09 s / 39 MB | 0.35 s / 123 MB |
| book_postgresql17_A4: decrypt | 0.18 s / 195 MB | 0.08 s / 38 MB | 0.32 s / 118 MB |
| book_postgresql17_A4: redact one word on page 3 | 2.21 s / 291 MB | 0.10 s / 60 MB | – |
| book_postgresql17_A4: linearize | unsupported | unsupported | 0.44 s / 132 MB |
| scan_1gb: split every 100 pages | 0.61 s / 3604 MB | 0.10 s / 68 MB | 0.38 s / 34 MB |
| scan_1gb: pages, reversed | 1.04 s / 4971 MB | 0.27 s / 24 MB | 0.36 s / 34 MB |
| scan_1gb: merge with itself | 2.23 s / 7972 MB | 0.31 s / 28 MB | 0.39 s / 60 MB |
| scan_1gb: rotate all pages | 1.00 s / 3965 MB | 0.26 s / 24 MB | 0.35 s / 34 MB |
| scan_1gb: rotate page 1, in place | 0.88 s / 3959 MB | 0.00 s / 15 MB | – |
| scan_1gb: crop all pages | 0.86 s / 3962 MB | 0.30 s / 26 MB | – |
| scan_1gb: metadata set title | 0.89 s / 3959 MB | 0.23 s / 21 MB | – |
| scan_1gb: stamp all pages | 0.94 s / 3972 MB | 0.30 s / 28 MB | – |
| scan_1gb: number --bates | 0.94 s / 3969 MB | 0.29 s / 27 MB | – |
| scan_1gb: compress (lossless) | 1.14 s / 3976 MB | 0.28 s / 32 MB | 0.34 s / 34 MB |
| scan_1gb: encrypt AES-256 | 1.97 s / 4048 MB | 0.29 s / 91 MB | 1.21 s / 35 MB |
| scan_1gb: decrypt | 1.59 s / 4057 MB | 0.66 s / 147 MB | 1.70 s / 34 MB |
| scan_1gb: redact one word on page 3 | 1.15 s / 3969 MB | 0.22 s / 25 MB | – |
| scan_1gb: linearize | unsupported | unsupported | 0.54 s / 36 MB |

Compression (`compress`, lossless unless noted): pdf_reference 32.5 MB to 18.7 MB (-42%),
progit 18.8 MB to 13.2 MB (-30%), attention 2.2 MB to 1.7 MB (-23%); scan_300dpi_imageonly
gains nothing losslessly (its pages are JPEG 2000 already) and goes from 21.5 MB to 4.5 MB (-79%)
with `--images` (150 dpi, quality 75; 0.21 s, 277 MB peak). `--images` decodes up to 8 pages at
once; decoded pixels set its peak (646 MB on the 1 GB scan, 9.3 s; `--threads 4`: 436 MB,
13.6 s). Outputs pass `qpdf --check`.

Notes: start-up does no work before parsing arguments (no OCR models, fonts or thread pools are
loaded until a command needs them). Reading commands open files lazily (memory-mapped, only the
cross-reference table and page tree up front). Writing commands read lazily too and stream
what they write; split and merge copy only the objects the kept pages reach. `info` with its structure summary
reads every page's resources and annotations; `--no-structure` and `--no-analysis` make it
cheaper on huge files.

## Adding a command

Add a module (or a function) under `apps/cli/src/cmd/` with an `Args` struct that flattens
`Common` (files and `--pages`), `Docs` (files only) or `EditFiles` (files and write options),
and a `run(args, &Global) -> Result<(), Fail>`. Print through `out::print_json`, `out::line` and
`out::emit` (so `batch` and `mcp` can capture it), give the JSON output type `Serialize` and
`JsonSchema`, register it in `main.rs` (`Command`, `dispatch`) and `meta.rs` (`META`,
`schema_of`). `commands`, `schema`, `batch` and `mcp` then pick it up. PDF logic belongs in
`reader-core` (reading) or `reader-ops` (structure and writing), not in the command.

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
`READER_SESSION=1` with `RUNE_DIRS_ROOT=<dir>` to test restore); `READER_TRACE=1` prints
timings, the tiles shown, and copied text to stderr. A snapshot waits for the visible page's
renders, so it shows finished pages.
