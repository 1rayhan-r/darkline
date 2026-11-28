//! What the tests share: the corpus, and PDFium (`READER_PDFIUM_LIB`), as an independent reader, is bound once
//! for the process: the tests run in one binary.

use pdfium_render::prelude::Pdfium;
use std::path::PathBuf;
use std::sync::OnceLock;

/// The corpus (scripts/fetch-corpus.sh): `READER_CORPUS`, else the repository's corpus/, as
/// reader-core's tests find it. The tests that read it skip a file that isn't there.
pub fn corpus_dir() -> PathBuf {
    std::env::var_os("READER_CORPUS").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus"))
}

/// PDFium, when `READER_PDFIUM_LIB` points at it.
pub fn pdfium() -> Option<&'static Pdfium> {
    static PDFIUM: OnceLock<Option<Pdfium>> = OnceLock::new();
    PDFIUM.get_or_init(|| std::env::var_os("READER_PDFIUM_LIB").map(|lib| Pdfium::new(Pdfium::bind_to_library(lib).expect("load PDFium")))).as_ref()
}
