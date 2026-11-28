//! Broken files are rebuilt by scanning for objects, in parallel chunks for big files
//! (vendored hayro-syntax). The rebuilt document must be the one a single scan gives.

use reader_core::Document;
use std::path::Path;
use std::process::Command;

#[test]
fn parallel_rebuild_matches_single_scan() {
    // Each run in a child process: HAYRO_SCAN_THREADS is read per scan, and tests share env.
    if let Ok(f) = std::env::var("BROKEN_XREF_DUMP") {
        let doc = Document::open(&f).unwrap();
        for i in 0..doc.page_count() {
            let s = doc.page_size(i).unwrap();
            let t = doc.text_page(i).map(|t| t.text().len()).unwrap_or(usize::MAX);
            println!("{i} {} {} {t}", s.w, s.h);
        }
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let files = ["synthetic/p50k_broken.pdf", "synthetic/ref_broken.pdf", "synthetic/progit_broken.pdf", "bench/broken/bad_startxref_paper.pdf"];
    let exe = std::env::current_exe().unwrap();
    // This test's name for --exact: its module path inside the test binary (`it::broken_xref`
    // gives `broken_xref::`), without the binary's own name.
    let name = match module_path!().split_once("::") {
        Some((_, module)) => format!("{module}::parallel_rebuild_matches_single_scan"),
        None => "parallel_rebuild_matches_single_scan".to_string(),
    };
    for f in files {
        let path = root.join(f);
        if !path.exists() {
            continue;
        }
        let dump = |threads: &str| {
            let out = Command::new(&exe)
                .args([name.as_str(), "--exact", "--nocapture", "--test-threads=1"])
                .env("BROKEN_XREF_DUMP", &path)
                .env("HAYRO_SCAN_THREADS", threads)
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).lines().filter(|l| l.split(' ').count() == 4).map(str::to_owned).collect::<Vec<_>>()
        };
        let one = dump("1");
        let many = dump("8");
        assert!(!one.is_empty(), "{f}: nothing opened");
        assert_eq!(one, many, "{f}");
    }
}
