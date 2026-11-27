# The outline: editing and generating it

Bookmarks are edited as one value: every change (add, rename, delete, move, nest, point at the
view, generate) builds the whole new tree and applies `Op::SetOutline` (`crates/ops/src/edit/outline.rs`),
so undo and redo work as for any edit, and the app's sidebar and `derringer outline get|set|generate`
share the same code.

## The tree

`outline::read` gives the first source's outline row for row as the reader lists it (`flatten`):
each `Entry` has a title, a target, its open state, its colour and style (`/C`, `/F`, carried as
stored) and children. A target is a view of a page (`Page`: page, and `left`, `top`, `zoom` in page
space), a link (`Uri`), or what the file had (`Kept`: its `/Dest` or `/A` as stored, a named
destination or any action, with the page it goes to for showing). Unchanged entries are written
back as they were; a retargeted one gets `[page /XYZ left top zoom]` in the page's user space.

Row operations work on the sidebar's flat rows: `insert` (nested by its neighbours: between a
parent and its first child it becomes the first child, else the row above's next sibling),
`move_row` (a drag's drop, with children), `indent` (under the entry above at its level),
`outdent` (after its parent; the entries after it become its children, so rows keep their order),
`remove`.

## Writing

The new tree is new objects linked as the spec says (`/Parent`, `/Prev`, `/Next`, `/First`,
`/Last`; `/Count` is the visible descendants, negative for a closed entry; the root counts every
visible entry) and the catalog's `/Outlines` points at it, so an incremental save appends only
those. A tree an earlier edit made is dropped (not written). With a new page list (`SetPages`), the
plan carries the edited outline like a file's own: entries for pages left out give way to their
children, and destinations follow their pages, also to pages from another file.

Checked by `crates/ops/tests/outline.rs`: round trips (also of progit, pdf_reference and pdf32000),
the links, undo and redo, page edits, `qpdf --check`, and PDFium reading the same tree
(`READER_PDFIUM_LIB`). Preview's reading (PDFKit, on the M5) matched ours entry for entry on the
test's files and on progit and pdf_reference after a round trip.

## Generating

`reader_core::outline::generate` (`Document::generate_outline`) reads the tagged structure's
headings (`H1`-`H6`, `H`, through the role map) when there are at least two, with their text from
their marked content. Otherwise it reads every page's lines with their size, weight (the font's,
or its name: "Bold", "Semibold"...) and ink (outline area per advance, for fonts that say nothing),
and keeps lines that are:

- set larger than the body text (the size most characters are in), or bold and numbered, or bold
  and alone on their line;
- not running heads or feet (the same line, digits aside, near the top or bottom of three pages
  or more), not on a contents page (four or more lines ending in a page number), not captions
  (`Figure`, `Table`, `Algorithm`...), not sentences, not table rows or figure labels;
- not in a style used more than three times a page on average (emphasis, not headings).

Numbered headings ("2.1", "Chapter 3", "A.1") say their depth; others nest under the last heading
set larger, beside one set alike, under a numbered one set alike when more of its numbered
siblings follow. A document title (the largest style, used once, on the first page) is left out.

Measured by stripping the outline and generating one
(`cargo run --release -p reader-core --example outline_eval -- FILE...`; `VERBOSE=1` lists
misses, extras and level differences). A match is the same page (±1) and alike titles; precision is
of the generated entries, recall of the original's:

| File | Pages | Original | Generated | Precision | Recall | Same level | Time |
|---|---|---|---|---|---|---|---|
| attention | 15 | 22 | 25 | 88.0% | 100% | 100% | 8 ms |
| progit | 501 | 123 | 449 | 26.7% (99.2% to the original's depth) | 97.6% | 100% | 56 ms |
| pdf_reference_1-7 | 1310 | 794 | 826 | 92.0% (93.2%) | 95.7% | 86% | 454 ms |
| pdf32000_2008 | 756 | 823 | 829 | 91.9% (94.1%) | 92.6% | 92% | 353 ms |

progit's outline stops at chapters and their first sections; the generated one goes a level
deeper, so its precision against the original's depth is the fair figure. pdf_reference is tagged,
but its producer's headings map to `P`, so it goes by the text. The extras are mostly a paper's
title block and figure labels (attention), a cover's lines, and bold labels that look like
headings.

## In the app

The sidebar's Outline tab is there for every document, with + (Add Bookmark, ⌘D) and Generate
Outline. Rows rename in place (double-click or Return), delete (⌫), drag to a new place, and
indent and outdent (Tab, Shift-Tab). A bookmark takes the selected text as its title, else the
first heading-like line in view (`outline::heading_near`), else "Page N", and goes among the others
in page order. A generated outline shows in the list for review (Use, Cancel) before it replaces
the document's. The Bookmarks menu has every action; Add Bookmark and Generate Outline have tool
ids (`bookmark`, `outline-generate`) for the tools row, not in its default set.
`scripts/linux-nested/outline.sh` checks the drag, rename, add, generate and save in a real window.
