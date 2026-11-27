# Deferred on purpose

What we chose not to do yet, why, and what would bring it back. One line each; the reasoning
lives in the linked decision when there is one. Add a line whenever something is deferred on
purpose (and remove it when it's done).

- **Certificate (PAdES) digital signatures**: deferred by the owner; visual signatures exist and leave the page and `/Sig` fields untouched so PAdES can go over them ([decisions](decisions.md#editing-in-the-app)). Deferred 2026-11-27. Back when: the owner asks for signed documents.
- **OCR of figure and screenshot text in born-digital PDFs, on request (like Live Text)**: automatic OCR is scans only; the CLI has `derringer ocr --force`. Deferred 2026-11-27. Back when: someone asks for it in the app (a menu item).
- **In-app pruning of half-written Vision (`e5bundlecache`) entries**: rejected for now; users rarely have them, the folder layout is Apple's private one, and the real fix is test harnesses not killing the app mid-compile. Deferred 2026-11-27. Back when: users hit stale entries.
- **PP-OCR on Core ML or the GPU, or our own OCR engine**: Vision is faster and as accurate on macOS. Deferred 2026-11-27. Back when: Vision falls short, or PP-OCR's speed matters on Linux.
- **Windows (the port, and printing)**: no Windows machine yet. Deferred 2026-11-27. Back when: there's a machine to build and test on.
- **Fast print: a clone plus an incremental update for "all pages with changes"**: the writer makes those jobs for now ([decisions](decisions.md#printing-a-print-ready-pdf-the-systems-own-print-path-and-dialog)). Deferred 2026-11-27. Back when: printing edited large files is slow.
- **Fast print: the stray cancelled AppKit job in the CUPS history**: harmless, and avoiding it means working around AppKit's print operation. Deferred 2026-11-27. Back when: users notice or it confuses a printer queue.
- **Printing hidden-layer pages as vector**: such pages print as images; stripping the hidden content instead would keep them vector ([decisions](decisions.md#printing-a-print-ready-pdf-the-systems-own-print-path-and-dialog)). Deferred 2026-11-27. Back when: layered documents print poorly.
- **Scrolling: a page wider than the view opens centred on its overflow** (PDFKit does): it opens at the left edge. Deferred 2026-11-27. Back when: wide pages are common in testing.
- **Scrolling: page gaps scale during a live pinch**: they snap at the commit. Deferred 2026-11-27. Back when: the jump is noticed.
- **Moving images clipped or masked together with other drawing** (and images in a clip that isn't a rectangle): they can be removed, not moved, since the clip would have to be split from what else it clips ([decisions](decisions.md#editing-in-the-app)). Deferred 2026-11-27. Back when: such images are common in files users edit.
- **Picking images in patterns, Type 3 glyphs and annotation appearances**: only images the page's content and its forms draw are picked. Deferred 2026-11-27. Back when: someone needs to move one.
- **Turning, cropping, replacing or nudging (arrow keys) a page's images, or several at once**: move, resize and remove only. Deferred 2026-11-27. Back when: users ask.
- **Dropping a removed image's bytes on an incremental save**: the object stays until a rewrite (Save As, `compress`), as with edited text ([decisions](decisions.md#editing-in-the-app)). Deferred 2026-11-27. Back when: removing images must shrink the file at once.
- **Corpus files with inline images and turned pages**: the tests build an inline image and turn a corpus page instead. Deferred 2026-11-27. Back when: a real file with them turns up.
- **Following links to the web and to other files** (URI, GoToR and Launch actions): only links within the document are followed; opening a URL needs a confirmation and a policy ([decisions](decisions.md#back-and-forward)). Deferred 2026-11-27. Back when: users ask to open web links from documents.
- **Back and Forward across restarts or after reordering pages**: the history lives with the tab, not the session, and an edit that moves pages leaves its places pointing at the old page numbers (clamped to the last page). Deferred 2026-11-27. Back when: users miss it after a restart or notice a wrong place.
- **Back and Forward buttons in the default tools row**: they have tool ids (`back`, `forward`) for a customised row; the keys, mouse buttons and View menu reach them. Deferred 2026-11-27. Back when: users want them on screen.
- **Linearization (`optimize --linearize`)**: says `unsupported`; it needs an object-ordering pass and hint tables ([decisions](decisions.md#pdf-writer-our-own-streaming-writer-in-reader-ops-lopdf-dropped)). Deferred 2026-11-27. Back when: fast web view matters for files we write.
- **Sharing logs on mobile**: there's no file manager to reveal the log into, so Settings would share the files instead (share sheet or download); the calls it needs exist ([logging](logging.md)). Deferred 2026-11-27. Back when: there's a mobile app.
