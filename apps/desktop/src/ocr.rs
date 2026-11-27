//! Where OCR plugs into the viewer: image-only pages that come on screen are recognised on a
//! worker and their words join the page's text layer, so selection, copy and search work on
//! scans. The recogniser comes from the `reader-ocr` crate once it lands; until then there is
//! none and this does nothing.

use crate::app::App;
use reader_core::{CancelToken, Document, PageKind, Recognizer};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

/// Resolution scans are recognised at.
const OCR_DPI: f32 = 300.0;

pub struct Ocr {
    recognizer: Option<Arc<dyn Recognizer>>,
    started: HashSet<(u64, usize)>,
    tx: Sender<(u64, usize)>,
    rx: Receiver<(u64, usize)>,
}

impl Default for Ocr {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self { recognizer: recognizer(), started: HashSet::new(), tx, rx }
    }
}

/// The recogniser to use, if one is built in.
fn recognizer() -> Option<Arc<dyn Recognizer>> {
    None
}

/// Queue OCR for on-screen pages that have no text but are covered by images.
pub fn visible(s: &mut App, doc: &Document, pages: std::ops::Range<usize>) {
    let Some(r) = s.ocr.recognizer.clone() else { return };
    for p in pages {
        // The prefetch worker has usually analysed on-screen pages already; skip until it has.
        let Some(a) = doc.cached_analysis(p) else { continue };
        if a.kind != PageKind::ImageOnly || !s.ocr.started.insert((doc.id(), p)) {
            continue;
        }
        let (doc, r, tx, waker) = (doc.clone(), r.clone(), s.ocr.tx.clone(), s.waker.clone());
        std::thread::spawn(move || {
            if doc.recognize(p, OCR_DPI, r.as_ref(), &CancelToken::new()).is_ok() {
                let _ = tx.send((doc.id(), p));
                if let Some(w) = waker {
                    w();
                }
            }
        });
    }
}

/// Pages whose OCR finished since the last call (their selection and search can now use it).
pub fn finished(s: &mut App) -> bool {
    let mut any = false;
    while let Ok((doc, page)) = s.ocr.rx.try_recv() {
        if s.trace {
            eprintln!("trace: OCR done for doc {doc} page {}", page + 1);
        }
        any = true;
    }
    any
}
