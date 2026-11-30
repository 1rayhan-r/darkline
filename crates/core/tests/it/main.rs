//! reader-core's integration tests: the OCR cache's security guards (H-5), a file truncated
//! underneath (L-5), the OCR text layer, fonts written inline, fake bold drawn a letter at a time,
//! and words set wide for emphasis.

mod fake_bold;
mod fonts;
mod letter_spacing;
mod jpeg;
mod ocr_cache;
mod ocr_merge;
mod truncated;
