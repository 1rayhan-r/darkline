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

`reader_core::outline::generate_from` (`Document::generate_outline`) takes one of two sources:
the contents pages' links, or the headings (`GenerateFrom::Toc`, `Headings`; `Auto`, the app's
Generate and the CLI's default, takes the contents pages when they clearly list the document:
eight entries or more, to six pages or more).

### From the contents pages

`outline::from_contents` looks through the front of the document (a fifth of it, 12 to 60 pages)
for contents pages: pages with links into the document on several lines, going forward in page
order (an index or a page of cross-references doesn't), eight or more, or three on a page that
says "Contents" and on the pages that follow it. A list of figures or tables after them ends
them. Links of one entry are one (a title and its number on one line, or a title over two lines
with no number on the first). The title is the text under the link with the dot leaders and the
page number taken off; when the link covers only the number, the text before it on its line. The
level is the entry's numbering ("1.2.3") when most entries are numbered, else its indent from
the page's own left edge, clustered.

### From the headings

`outline::generate` reads the tagged structure's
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

Two more rules: a list of names ("Ada Lovelace, Alan Turing, Grace Hopper") is authors, and a
numbered heading isn't a table cell for having text beside it (the other column's, "2 Method" in
a two-column paper). Neither changes the four files' outlines above. `outline::text_headings` is this heuristic over pages' `HeadingLines`;
the Markdown export (`docs/export.md`) uses it too.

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

The same measure for the contents pages (`OUTLINE_FROM=toc`), beside the headings'; "to its own
depth" counts only the original's entries no deeper than the generated outline goes:

| File | Source | Generated | Precision | Recall | Recall to its own depth | Same level | Time |
|---|---|---|---|---|---|---|---|
| progit | contents | 120 | 100% | 97.6% | 97.6% | 100% | 8 ms |
| progit | headings | 449 | 26.7% | 97.6% | 97.6% | 100% | 42 ms |
| pdf32000_2008 | contents | 106 | 99.1% | 12.8% | 54.1% | 99% | 13 ms |
| pdf32000_2008 | headings | 829 | 91.9% | 92.6% | 92.6% | 92% | 155 ms |
| pdf_reference_1-7 | contents | 118 | 100% | 14.9% | 77.1% | 97% | 9 ms |
| pdf_reference_1-7 | headings | 826 | 92.0% | 95.7% | 95.7% | 86% | 298 ms |
| attention | contents | 0 (no contents page) | | | | | 8 ms |

A contents page is exact but lists fewer levels than these outlines: pdf_reference's and
pdf32000's go two levels deep (chapters and sections) where their outlines go four, and
pdf32000's lists no annex sections, so their recall is the contents page's, not the method's. Auto
takes the contents pages for all three (the preview's From Headings gives the deeper, noisier
outline in one click); attention, without one, goes by its headings.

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
in page order. A generated outline shows in the list for review (Use, Cancel, and From Headings or From
Contents for the other source), saying which source it came from, before it replaces the
document's. The Bookmarks menu has every action; Add Bookmark and Generate Outline have tool
ids (`bookmark`, `outline-generate`) for the tools row, not in its default set.
`scripts/linux-nested/outline.sh` checks the drag, rename, add, generate and save in a real window.

Entries with children have a disclosure arrow: a click folds or unfolds one, Option-click
everything below it too, ← and → the picked one (← again goes to its parent, → to its first
child; ⌥← and ⌥→ everything below it), and Bookmarks ▸ Expand All and Collapse All the whole outline. Folding starts from the
file's open state and is a view state (`docs/decisions.md`). The filter (⌘F while the outline has
focus, the list's magnifier, or Bookmarks ▸ Filter Outline) lists the matching entries with their
ancestors dimmed, the match marked; it ignores case and accents as the document search does
(`search::fold_text`), Return goes to the first match (a jump Back returns from), Esc clears it.
The rows listed are recomputed only when the folding or the filter changes, from titles folded
once when the outline is read, into buffers that are reused (`apps/desktop/src/outline.rs`): on
pdf_reference a keystroke takes 0.03-0.07 ms and a fold under 0.01 ms; the list is virtualised.
`scripts/linux-nested/outline-view.sh` checks the arrows, Option-click, ← and →, ⌘F, typing,
Return and Esc in a real window.