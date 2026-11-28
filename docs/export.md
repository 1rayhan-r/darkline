# Export: Markdown and plain text

\`reader-export\` turns a PDF into Markdown (CommonMark with GFM tables and footnotes) or plain
text, deterministically: geometry and the fonts' own information, no models. The CLI's
\`derringer export\`, \`text --format markdown\`, the app's File ▸ Export ▸ Markdown… and Text…,
and Edit ▸ Copy as Markdown all run it. Word and Excel are the next phases
(\`pdf-reader-research/export.md\`; \`docs/deferred.md\`); its document model
(\`reader_export::Block\`) is made for them.

## The pipeline

1. **Pages, in parallel** (\`page.rs\`), each read with styles (\`Document::styled_page\`: its text
   layer with each character's style, OCR words merged when the page has them, and what it
   draws):
   - lines as styled spans: bold (the font's weight, its name, or ink within its family),
     italic and fixed pitch (the descriptor's \`/Flags\` and \`/ItalicAngle\`, or the name, or
     uniform advances over enough Latin letters), raised marks, links (a link's rectangle over
     the characters);
   - gaps: several spaces in code, none between two CJK characters a justified line spread
     apart;
   - **tables** (\`tables.rs\`): ruled (**lattice**: the page's ruling lines merged, clustered
     into a grid, cells merged where an inner rule is missing, each word in the cell holding its
     centre, a cell's lines joined), between horizontal rules only (**hybrid**, booktabs: rows
     from baselines, columns from the gutters no row covers, a header phrase spanning columns
     heading each, header rows joined into GFM's one), borderless (**stream**: rows splitting
     into short cells at the same places, with a column of figures or every row filled alike).
     Code (lines in a fixed-pitch font) is never a stream or hybrid table;
   - figures: images an inch or more each way, less than the whole page; the short lines on
     one are its labels;
   - a footnote mark set as a line of its own joins the line it marks;
   - lines into blocks (just above, overlapping or aligned, the same size and kind; code
     keeps its blank lines);
   - reading order: the page's own when no paragraph comes after one it sits above in the same
     column, else a recursive XY-cut preferring column cuts.
2. **The document, in order** (\`doc.rs\`):
   - body size, the vocabulary (for broken words), running heads and feet (the same line,
     digits aside, in the top or bottom 10% of three pages or more, \`outline::furniture_key\`;
     page numbers anywhere in those bands);
   - headings: the tagged structure's (\`H1\`-\`H6\`, two or more) or the outline generator's
     heuristic (\`outline::text_headings\`, \`docs/outline.md\`); its document title becomes \`#\`
     and the rest go down a level; without one, the first page's largest line well above the
     body (the topmost of a tie);
   - footnotes: a block in the bottom 40%, smaller than the body, starting with a mark; the
     page's raised marks matching one become GFM references (\`[^n]\`);
   - each run of lines: code (80% fixed pitch; one word alone is inline code), a caption
     (\`Figure 3:\`, \`Table 2 –\`), list items (bullets, \`1.\` \`1)\` numbering that follows on,
     continuation lines indented past the marker; nesting by the markers' indents), or
     paragraphs (split where a line ends short after a sentence, a CJK line or a line much
     shorter than the block; at a first-line indent; at a change of size or weight);
   - **broken words**: a line ending in a hyphen after a letter, the next starting in lower
     case: joined without the hyphen, unless the document spells the word with one and never
     without, or the rest is a compound (\`to-German\`) or a compound's second half
     (\`aligned\`, \`based\`, \`wise\`… after a word); a soft hyphen always goes;
   - paragraphs continued across blocks and pages (no closing punctuation, the next in lower
     case), past the footnotes, figures and page marks between;
   - internal links to a heading become \`#anchor\` links (GitHub's anchors).
3. **Writers**: Markdown (\`markdown.rs\`: escaping, \`**\`/\`*\`/code spans with their edge spaces
   outside, nested lists indented to their parent's content, fences longer than any run of
   backticks inside) and plain text (\`text.rs\`).

The core gives it, at no cost to text extraction or rendering (\`docs/perf.md\`, "Export"):
\`PageContent::rules\` (straight horizontal and vertical strokes and thin bars, from
\`Backend::content_styled\` only), \`PageContent::fonts\` (each font's \`/BaseFont\`, bold, italic,
fixed pitch; the vendored \`GlyphRun::font_dict\`, \`vendor/README.md\`), \`TextChar::style\` (in
the struct's padding: a character is still 44 bytes) and \`TextPage::styles\`. The text layer now
also maps the radicals some CJK fonts give their ideographs (\`⺠\` is \`民\`, Kangxi and CJK
Radicals Supplement) and keeps full-width punctuation (\`，\`) as it is.

## Options

| | Markdown | Plain text |
|---|---|---|
| Pages | all, a range (\`-p\`), the current page or a selection (app) | the same |
| Images | \`NAME_images/\` beside the output (the default when writing a file: JPEG and JPEG 2000 as stored, else PNG), or none | none |
| Page marks | \`<!-- page N -->\` (\`--page-markers\`; \`text --format markdown\` always) | a form feed between pages (\`--page-breaks ff\`) |
| Layout | | \`paragraphs\` (default: a line per paragraph, blank lines between blocks, furniture left out), \`lines\` (the page's lines, broken words joined; what \`derringer text\` prints), \`layout\` (positions kept with spaces) |
| Front matter | YAML from the document's metadata (\`--front-matter\`) | |
| Furniture | left out (\`--keep-furniture\` keeps it) | left out in paragraphs |
| Scans | their OCR text (\`--ocr auto\`, the app's checkbox), through the OCR cache | the same |

The report (\`reader.export/1\`): pages, blocks by kind, each table's page, size and method,
images saved, where the headings came from, OCR pages, pages without text, pages with glyphs
that map to no characters (try OCR), furniture lines left out, characters, ms.

## In the app

File ▸ Export ▸ Markdown… and Text… open a small sheet: Pages (All, Current Page, Range, typed as
\`1-5, 8\`), then for Markdown "Save images in a folder beside it", "Mark where pages start", "Add
the document's info at the top", for text the layout and "Separate pages with form feeds", and
"Recognise text in scanned pages" when the pages include scans. Export… asks where (the save
panel, \`NAME.md\` or \`NAME.txt\` beside the PDF), then exports on a worker ("Exporting…"; Cancel
stops it) and writes the file whole before renaming it into place. The options last the session.
Edit ▸ Copy as Markdown (⌥⌘C; Ctrl+Shift+C on Windows and Linux) and the page's right-click
menu copy the selection as Markdown: headings, lists, code, emphasis and links, no tables or
images.

## Evaluation (\`scripts/export-eval.sh\`)

A fixed set against ground truth, with the other tools' outputs scored the same way (\`OTHERS=\`,
\`--run-others\` runs pdftotext, PyMuPDF4LLM's legacy mode and Docling when installed): attention
(arXiv LaTeX source), GQA (two columns; LaTeX), progit pages 30–49 (AsciiDoc), pdf32000 pages
20–39 (its outline, and three tables' cells typed in \`scripts/export-eval/pdf32000-tables.json\`),
udhr_chn, f1040, and the six generated UDHR files with their text. The metrics are in
\`scripts/export-eval/score.py\`. Linux, 2026-11-28; pdftotext 26.01, PyMuPDF4LLM 2.2
(\`use_layout(False)\`), Docling 2.154 on CPU (16 threads, no OCR):

| Metric | File | Ours | pdftotext | PyMuPDF4LLM legacy | Docling | Target |
|---|---|---|---|---|---|---|
| Paragraphs found in order (anchors) | attention | **0.839** | 0.806 | 0.806 | 0.806 | ≥ 0.82 |
| | GQA (2 columns) | 0.815 | 0.815 | 0.815 | 0.815 | ≥ 0.82 (no tool passes 0.815) |
| Word edit similarity | attention | 0.569 (txt 0.585) | 0.563 | 0.541 | 0.590 | ≥ pdftotext |
| | GQA | 0.438 (txt 0.462) | 0.457 | 0.409 | 0.465 | ≥ pdftotext |
| | progit | 0.558 | 0.557 | 0.557 | 0.560 | ≥ pdftotext |
| Heading F1 | attention | **0.917** | | 0.000 | 0.898 | ≥ 0.90 |
| | GQA | 0.741 | | 0.000 | 0.759 | ≥ 0.90 (not met) |
| | progit 30–49 | **0.914** | | 0.653 | 0.914 | ≥ 0.90 |
| | pdf32000 20–39 | **1.000** | | 0.000 | 0.984 | ≥ 0.90 |
| Words left broken | attention + GQA | **0** | 0 | 0 | 0 | 0 |
| Compounds joined wrongly (\`multiquery\`, \`sequencealigned\`) | attention + GQA | **0** | 6 | 6 | 6 | 0 |
| Copyright footer kept (of 20) | pdf32000 | **0** | 20 | 20 | 0 | 0 |
| Tables found (15 captioned) | pdf32000 | 15 | | 15 | 15 | 15 |
| Labelled cells exact | pdf32000 | **0.975** | | 0.802 | 0.864 | ≥ 0.95 |
| Code blocks fenced (50 in the source) | progit | 56 | | 0 | 48 | ≥ 45 |
| Code lines kept whole in fences | progit | **0.965** | | 0.000 | 0.041 | ≥ 0.90 |
| Spaces between CJK characters | udhr_chn | **0** | 2160 | 2409 | 2469 | 0 |
| Text similarity | UDHR Arabic / Hebrew | **0.999 / 1.000** | 0.927 / 0.945 | 0.885 / 0.972 | 0.929 / 1.000 | |
| | UDHR Chinese / Japanese / Korean | 1.000 / 0.995 / 0.997 | 1.000 / 1.000 / 0.993 | 1.000 / 1.000 / 0.997 | 0.999 / 1.000 / 0.997 | |
| | UDHR English | 0.999 | 0.760 | 1.000 | 0.999 | |

Speed, whole process (Markdown), best of three: pdf_reference 1,310 pages in 0.58 s (**0.44 ms
a page**), pdf32000 756 pages 0.27 s (0.36), progit 501 pages 0.10 s (0.20); **0.38 ms a page**
over the four (target ≤ 2; on one thread 2.9 ms, `docs/perf.md`). On the small set, a process
each (startup dominates one-page files): ours 3.0 ms a page, pdftotext 3.6, PyMuPDF4LLM legacy
78, Docling 837.

What the numbers don't show, and why the two misses:
- GQA's headings: "Checkpoint conversion …" is a bold run-in paragraph head (\`\\paragraph\`),
  taken as a heading with its first words; the reference's "Grouped-query attention" is a macro
  the scorer can't expand, and "References" isn't a \`\\section\`. Ours lists every section.
- GQA's anchors: the 18% no tool finds are reference paragraphs the PDF doesn't have as text
  (tables, figures, an appendix).
- The generated UDHR files set every line alike, so a title over its first paragraph ("Universal
  Declaration of Human Rights" / "Preamble") joins it: nothing tells them apart.
- Vector figures (attention's Figure 1) keep their labels as loose text.

## Tests

`scripts/export-check.sh` (headless: the sheet, the save dialog answered, the Markdown with its
images and the text written, Copy as Markdown) and `scripts/linux-nested/export.sh` (real Wayland
windows: the submenu, the sheet, the portal's save dialog, Copy as Markdown). On macOS (M5,
2026-11-28): File ▸ Export ▸ Markdown… and Text… fired through Rune's headless model of the menu
bar (`{"menu": "Markdown…"}`), the sheet, the save dialog answered and both files written; ⌥⌘C
in a real window copied the selection as Markdown.

\`crates/export/tests/it\`: a fixture built in code (a title, numbered headings, a broken word,
italic, a list, code, a ruled table, a paragraph over the page, a running footer) through every
writer and mode, the report, a selection; and corpus checks (attention's tables and compounds,
pdf32000's Table 6 and footer, progit's code, udhr_chn's spaces), skipped without \`corpus/\`.
\`apps/cli/tests/it/cli.rs\` (\`export_markdown_and_text\`): stdout, a file, the report, the input
never overwritten, the schema.
