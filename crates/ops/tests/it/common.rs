//! What the tests share: the corpus, and PDFium (`READER_PDFIUM_LIB`), as an independent reader, is bound once
//! for the process: the tests run in one binary.

use pdfium_render::prelude::Pdfium;
use std::path::{Path, PathBuf};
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

/// A test's own temporary folder, `reader-{name}-{pid}` (emptied first), removed when the test
/// ends, passed or failed: the tests run many times, each run a new process id.
pub struct Tmp(PathBuf);

impl Tmp {
    pub fn new(name: &str) -> Tmp {
        let dir = std::env::temp_dir().join(format!("reader-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Tmp(dir)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl std::ops::Deref for Tmp {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Tmp {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
