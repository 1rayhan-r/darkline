# Deferred on purpose

What we chose not to do yet, why, and what would bring it back. One line each; the reasoning
lives in the linked decision when there is one. Add a line whenever something is deferred on
purpose (and remove it when it's done).

- **Certificate (PAdES) digital signatures**: deferred by the owner; visual signatures exist and leave the page and `/Sig` fields untouched so PAdES can go over them ([decisions](decisions.md#editing-in-the-app)). Deferred 2026-11-27. Back when: the owner asks for signed documents.
- **OCR of figure and screenshot text in born-digital PDFs, on request (like Live Text)**: automatic OCR is scans only; the CLI has `derringer ocr --force`. Deferred 2026-11-27. Back when: someone asks for it in the app (a menu item).
- **In-app pruning of half-written Vision (`e5bundlecache`) entries**: rejected for now; users rarely have them, the folder layout is Apple's private one, and the real fix is test harnesses not killing the app mid-compile. Deferred 2026-11-27. Back when: users hit stale entries.
- **PP-OCR on Core ML or the GPU, or our own OCR engine**: Vision is faster and as accurate on macOS. Deferred 2026-11-27. Back when: Vision falls short, or PP-OCR's speed matters on Linux.
- **Windows (the port, and printing)**: no Windows machine yet. Deferred 2026-11-27. Back when: there's a machine to build and test on.
- **Resize: link destinations and structure BBoxes**: `Op::Resize` moves annotations but not the coordinates in /Dest arrays (`/XYZ`, `/FitR`) or tagged-PDF `/BBox` attributes, so a link may land a little off on a resized page ([decisions](decisions.md#editing-in-the-app)). Deferred 2026-11-27. Back when: resized documents with precise destinations matter.
- **Crop: each page fitted to its own content in the app**: the app applies one box to every chosen page; `derringer crop --auto` fits each page. Deferred 2026-11-27. Back when: users crop scanned books in the app.
- **Crop in the default tools row**: it has a tool id (`crop`) and an Edit menu entry; whether it joins `tools::DEFAULT` is the design's call. Deferred 2026-11-27. Back when: the design agrees.
- **A customisable tools row (Customize…)**: tool ids exist (`image` isn't in the default row) but there's no UI to pick them. Deferred 2026-11-27. Back when: users want a different row.
- **Fast print: a clone plus an incremental update for "all pages with changes"**: the writer makes those jobs for now ([decisions](decisions.md#printing-a-print-ready-pdf-the-systems-own-print-path-and-dialog)). Deferred 2026-11-27. Back when: printing edited large files is slow.
- **Fast print: the stray cancelled AppKit job in the CUPS history**: harmless, and avoiding it means working around AppKit's print operation. Deferred 2026-11-27. Back when: users notice or it confuses a printer queue.
- **Printing hidden-layer pages as vector**: such pages print as images; stripping the hidden content instead would keep them vector ([decisions](decisions.md#printing-a-print-ready-pdf-the-systems-own-print-path-and-dialog)). Deferred 2026-11-27. Back when: layered documents print poorly.
- **Scrolling: a page wider than the view opens centred on its overflow** (PDFKit does): it opens at the left edge. Deferred 2026-11-27. Back when: wide pages are common in testing.
- **Scrolling: page gaps scale during a live pinch**: they snap at the commit. Deferred 2026-11-27. Back when: the jump is noticed.
- **Moving images already in a page's own content**: only images added with Add Image move; the rest is editing the page's drawing ([decisions](decisions.md#editing-in-the-app)). Deferred 2026-11-27. Back when: users ask to move a document's own pictures.
- **Linearization (`optimize --linearize`)**: says `unsupported`; it needs an object-ordering pass and hint tables ([decisions](decisions.md#pdf-writer-our-own-streaming-writer-in-reader-ops-lopdf-dropped)). Deferred 2026-11-27. Back when: fast web view matters for files we write.
- **Sharing logs on mobile**: there's no file manager to reveal the log into, so Settings would share the files instead (share sheet or download); the calls it needs exist ([logging](logging.md)). Deferred 2026-11-27. Back when: there's a mobile app.
