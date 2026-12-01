//! reader-core's integration tests: the OCR cache's security guards (H-5), a file truncated
//! underneath (L-5), the OCR text layer, fonts written inline, fake bold drawn a letter at a time,
//! words set wide for emphasis, and pages read in any order being the same pages.

mod fake_bold;
mod fonts;
mod letter_spacing;
mod jpeg;
mod ocr_cache;
mod ocr_merge;
mod page_order;
mod truncated;
