//! Edits, journals and saves a PDF in a loop, for scripts/crashloop.py to kill at random moments
//! (docs/decisions.md, "Never losing work"). Each step is logged (and synced) before it's taken:
//!   journaled N      N operations are in the journal
//!   before HASH      a save starts; the file is HASH
//!   saved MODE HASH  the save is done
//!
//!   crashloop FILE JOURNAL_DIR SEED          edit, journal and save until killed
//!   crashloop --check FILE JOURNAL_DIR       what's left: the file opens, the journal restores

use reader_ops::Bytes;
use reader_ops::edit::journal::{self, Fit, Journal};
use reader_ops::edit::{self, Anchor, EditDoc, Op, SaveMode, SaveOptions, StampFont, StampSpec};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

fn hash(path: &Path) -> String {
    Sha256::digest(std::fs::read(path).unwrap_or_default()).iter().map(|b| format!("{b:02x}")).collect()
}

fn open(path: &Path) -> EditDoc {
    edit::open(Arc::new(Bytes::open(path).expect("open")), None, Some(path)).expect("edit")
}

fn mtime(path: &Path) -> i128 {
    std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as i128)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args[0] == "--check" {
        check(Path::new(&args[1]), Path::new(&args[2]));
        return;
    }
    let (file, dir, seed) = (Path::new(&args[0]), Path::new(&args[1]), args[2].parse::<u64>().unwrap());
    let mut rng = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    let mut next = move |n: u64| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng % n
    };
    let mut log = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("steps.log")).unwrap();
    let mut say = |line: String| {
        writeln!(log, "{line}").unwrap();
        log.sync_data().unwrap();
    };
    let spec = StampSpec { font: StampFont::Helvetica, size: 10.0, color: [0.8, 0.0, 0.0], opacity: 1.0, rotate: 0.0, anchor: Anchor::Bottom, margin: 12.0, offset: (0.0, 0.0), under: false };
    loop {
        let mut doc = open(file);
        let opened_at = mtime(file);
        let pages = doc.page_count() as u64;
        for _ in 0..1 + next(4) {
            let page = next(pages) as usize;
            let op = match next(3) {
                0 => Op::Rotate { pages: vec![page], degrees: 90, absolute: false },
                1 => Op::Stamp { items: vec![(page, format!("crash test {}", next(1000)))], spec: spec.clone() },
                _ => {
                    let (id, date) = edit::annots::stamp();
                    let markup = edit::annots::Markup { shape: edit::annots::Shape::Square([20.0, 20.0, 120.0, 80.0]), color: [0.0, 0.0, 1.0], opacity: 1.0, width: 2.0, contents: None };
                    Op::AddMarkup { page, markup, id, date }
                }
            };
            doc.apply(op).expect("apply");
            // An encrypted file's edits aren't journaled (until its first save writes it decrypted).
            if journal::allowed(&doc) {
                Journal::of(&doc, opened_at).unwrap().write(dir).expect("journal");
                say(format!("journaled {}", doc.history().len()));
            }
        }
        let mode = if next(2) == 0 { SaveMode::Incremental } else { SaveMode::Rewrite };
        say(format!("before {}", hash(file)));
        // An encrypted file can't take an update (it's written decrypted): the default mode.
        let r = doc.save(file, true, &SaveOptions { mode, ..Default::default() }).or_else(|_| doc.save(file, true, &SaveOptions::default())).expect("save");
        journal::remove(dir, file).expect("remove journal");
        say(format!("saved {} {}", r.mode, hash(file)));
    }
}

/// After a kill: the file must be the version before the save that was under way, or a complete
/// new one (it opens, with every page, and qpdf checks it: the script runs qpdf); a journal left
/// must be whole and, if the file is the one it was made on, replay every operation it holds.
fn check(file: &Path, dir: &Path) {
    let steps = std::fs::read_to_string(dir.join("steps.log")).unwrap_or_default();
    let last = steps.lines().last().unwrap_or("");
    let before = steps.lines().rev().find_map(|l| l.strip_prefix("before ")).unwrap_or("");
    let now = hash(file);
    let doc = open(file);
    let mid_save = last.starts_with("before ");
    let state = if !mid_save { "edit" } else if now == before { "save-old" } else { "save-new" };
    let journaled = steps.lines().rev().take_while(|l| !l.starts_with("saved ")).find_map(|l| l.strip_prefix("journaled ")).and_then(|n| n.parse::<usize>().ok());
    let files = journal::list(dir);
    let restored = match files.as_slice() {
        [] => {
            // No journal: nothing was unsaved, or the save finished and removed it.
            assert!(journaled.is_none() || state == "save-new", "edits were journaled ({journaled:?}) but no journal is left ({state})");
            "none".to_string()
        }
        [one] => {
            let j = Journal::read(one).expect("a journal left behind reads back whole");
            match j.fit() {
                Fit::Same => {
                    let mut d = j.open(None).expect("journal opens");
                    let (n, err) = j.replay(&mut d);
                    assert!(err.is_none() && n == j.ops.len(), "replayed {n} of {}: {err:?}", j.ops.len());
                    assert!(journaled.is_none_or(|k| n >= k), "the journal holds {n}, {journaled:?} were journaled");
                    format!("replayed {n}")
                }
                // The save had replaced the file before the journal could go: said so, not applied.
                Fit::Changed(_) => {
                    assert_eq!(state, "save-new", "the journal doesn't fit, yet no save replaced the file");
                    "stale (file saved)".to_string()
                }
                Fit::Missing => panic!("the file is missing"),
            }
        }
        more => panic!("{} journals", more.len()),
    };
    println!("ok {state} pages={} journal={restored}", doc.page_count());
}
