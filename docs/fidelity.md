# Fidelity against PDFium

How our engine (the vendored hayro: `vendor/hayro-*` and the renderer in `crates/core/src/hayro/render`)
compares with PDFium on real-world PDFs, and the fixes it led to. Fixes go into the vendored crates as
patches that could become upstream PRs (`vendor/README.md` lists each); hayro stays general.

## The sweep

`scripts/fidelity.py` runs every file of a corpus through both engines, each file and engine in its
own process (8 GB, 60 s), and classifies each file:

- **crash** (the process died), **panic**, **hang** (60 s);
- **error**: we refuse a file PDFium draws a page of; **both-refuse** and **pdfium-refuses** apart;
- **page-count**, **page-size** (more than a pixel);
- **visual**: on a page at 1x or 2x, over 0.5% of the pixels differ beyond anti-aliasing (a channel
  outside the other render's 3×3 range widened by 64, either way round); else **match**.

```
cargo build --release -p reader-core --example fidelity
READER_PDFIUM_LIB=~/.local/opt/pdfium/lib/libpdfium.so scripts/fidelity.py theirs   # once
scripts/fidelity.py ours RUN                     # first 2 pages, 1x and 2x, against PDFium's
scripts/fidelity.py report RUN [BASE]            # classes, worst files; vs BASE: moves, pixels, time
```

Each page's pixels are hashed, so a report against a base run lists every page whose pixels changed
(the gate: only where a fix means to). Mismatching pages are written beside PDFium's with a diff.
`PROBE=other-binary` runs another build with the same output (an upstream checkout's probe, to see
what upstream already fixes). `scripts/vendor-patch.sh CRATE` regenerates `vendor/CRATE.patch`.

## The corpus (linux, `~/workspace/fidelity`, never in the repo)

3,042 distinct files (by SHA-256), 1.1 GB; `manifest.tsv` records each one's source, licence and
origin: pdf.js's `test/pdfs` (1,104) and the linked files cheap to fetch (305 of 465, at most 15 MB),
PDFium's `testing/resources` (343, plus 458 made from its `.in` templates), qpdf's test files (699),
Poppler's test suite (83), `corpus/` and `corpus/bench` (35), and the heavy real-world set from
`pdf-reader-bench` under 40 MB (15: maps, CAD, CJK, huge manuals, broken xref, object streams,
linearized, forms, annotations).

## Results (2026-11-28)

| Class | Before | After |
|---|---:|---:|
| match | 2,612 | 2,643 |
| visual | 237 | 241 |
| error (we refuse, PDFium draws) | 22 | 18 |
| page-size | 32 | 3 |
| page-count | 14 | 14 |
| crash | 3 | 1 |
| both-refuse / pdfium-refuses / pdfium-failed | 103 / 16 / 3 | 103 / 16 / 3 |

Upstream hayro main (`1886354`, probed as it is) matches 2,610: its changes since 0.9.0 fix few of these
(its dash-period fix, #1748, is backported here; its eager page tree counts differ from PDFium on 28 files).
The visual class grew by the files whose page size is now right and whose pixels still differ.

Pages whose pixels changed: the 26 + 3 page-size files and the files PDFium refuses that have no
media box (Letter now), the 4 attachment-only encrypted files (open now), and stencils painted with a
pattern (crisper edges, by eye the same). Engine speed and memory (the bench's engine documents this
machine has, base and fixed builds interleaved, 5 runs, load 20–40): peak memory the same on all 15,
times within the noise.

## Second round (fidelity-2, 2026-11-28)

The three groups the first round left: non-embedded CJK fonts, annotations without appearances, the
dash crash. Against the first round's result:

| Class | Before | After |
|---|---:|---:|
| match | 2,643 | 2,655 |
| visual | 241 | 230 |
| crash | 1 | 0 |

The other classes are unchanged.

- **Non-embedded CJK fonts** draw with the system's fonts (`crates/core/src/hayro/system_fonts.rs`,
  core feature `system-fonts`, on in the CLI and desktop app). hayro asks through its existing font
  resolver; the provider picks a system font for the CID collection (Japan1, GB1, CNS1, Korea1) and
  serif or sans from the flags or the name, as Poppler and PDFium do. Two hayro-font bugs it exposed
  are fixed. On the 76 corpus files with such fonts, mean pixel difference 1.71 → 0.95%, files over
  2% 22 → 17 (one perf test file 24 → 3.6%). The font list loads only when a page needs a CJK font:
  other files open as before, and the first CJK page costs about 50 ms and 30 MB more.
- **Annotations and form fields without `/AP`** get an appearance at draw time, in hayro-interpret, as
  PDFium and pdf.js make them. Covered: markup (square, circle, line, polyline, polygon, ink, the four
  text marks, a note's icon, free text) and fields (text, combo box, check box, radio). On the 152 files
  lacking appearances, mean difference 0.63 → 0.42%. We don't reuse ops's generators
  (`ops::edit::forms`, `annots`): they write into an `EditDoc` and walk the whole document at open,
  where drawing the page's own annotations costs nothing elsewhere. Their values are now page text
  too, as with fields that have appearances; compare reports a changed field once.
- **The dash crash:** a stroke with over 100,000 dashes along it is dashed only where it crosses the
  target. `long_dashed_line.pdf` draws in 0.01 s and 32 MB.

Pages whose pixels changed: the CJK files, the files lacking appearances (and one fuzzed file whose
damage hides one), the dashed line. Two PDFium test files moved match → visual because PDFium's and
the system's substitute fonts differ. Speed and memory (the bench's engine documents, base and new
interleaved): peak memory the same on all 15, times within the noise.

## What's left, and why

- **visual (230), a long tail:** most PDFium test files exercise one PDFium bug each. The groups seen
  in the real-world files:
  - *non-embedded Latin fonts with Identity-H encoding*: the system font provider substitutes only CJK
    collections (PDFium often draws these wrong too);
  - *generated appearances*: still missing rotated widgets (`/MK /R`), list boxes, push buttons,
    `/NeedAppearances` (fields that have an `/AP` are drawn as it is) and line endings;
  - *transfer functions* (`/TR`) and *knockout groups*: not implemented in hayro;
  - *colour management* (CalGray gamma, ICC, CMYK) and *hairlines* (PDFium snaps them to the pixel
    grid): engine differences, not bugs;
  - *PDFium wrong*: large plans drawn as grey boxes at 1x (pdf.js issue10989, 15492, 9650), Brotli
    streams (PDFium lacks the filter); a non-embedded font PDFium draws as boxes.
- **error (18):** PDFium regression files with broken structure (duplicate object numbers, `/Pages`
  pointing back at the catalog, a self-referencing object stream) where PDFium finds a page; three are
  documents without pages, which reader-core refuses by design; `encrypted-attachment.pdf` encrypts
  only attachments but asks for the password at opening (`/AuthEvent` absent), so it stays refused.
  A broken xref turns a password error into "invalid" (hayro's repair path drops it).
- **page-count (14):** PDFium reports the root's `/Count` when the tree holds fewer pages, and counts a
  page referenced several times once per reference; hayro counts the pages there are.
- **page-size (3):** PDFium's own test pages with conflicting boxes.
- **crash:** none (`long_dashed_line.pdf` fixed in the second round).
