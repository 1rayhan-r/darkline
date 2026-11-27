# pdf-reader (working name)

A free, native PDF reader built in Rust on [Rune](https://github.com/anomalyco/rune). Super fast, crystal-clear rendering, instant loading, tabs, text selection, and OCR so text inside images can be selected like any other text. An editor comes later.

## Layout

| Path | Crate | What it is |
|---|---|---|
| `crates/core` | `reader-core` | Everything PDF: parsing, page rendering, text extraction and hit-testing, search. No UI dependencies, so a future mobile app can reuse it. |
| `crates/ocr` | `reader-ocr` | Text recognition for image content (scans, screenshots, figures), returning words with positions so the app can select them. |
| `apps/desktop` | `reader-desktop` | The Rune desktop app: window, tabs, viewer, selection, copy. |

See `AGENTS.md` for the rules.
