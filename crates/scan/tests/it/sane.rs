#![cfg(target_os = "linux")]
//! The SANE backend against SANE's own `test` backend (no hardware, no root). SANE reads
//! `SANE_CONFIG_DIR` when it starts, once a process, so each case runs in a child process of this
//! test binary with its own configuration.
//!
//! They run only when asked: `READER_SANE_TESTS=1` (`scripts/scan-check-sane.sh`); otherwise each
//! returns at once. SANE's test backend can hang under heavy load (a libsane bug, below), and plain
//! `cargo test` allows no test that can. A case is skipped where libsane or its test backend isn't
//! installed, and fails instead with `READER_SANE_REQUIRED=1` (which also turns them on).

use reader_scan::*;
use std::time::Duration;

const CHILD: &str = "READER_SCAN_SANE_CASE";

/// Whether the SANE tests run (see the top).
fn wanted() -> bool {
    let on = |k: &str| std::env::var_os(k).is_some_and(|v| v == "1");
    on("READER_SANE_TESTS") || on("READER_SANE_REQUIRED")
}

/// Run `case` in a child with a SANE configuration of just the test backend (and `conf` for it);
/// false when SANE or its test backend isn't installed here.
fn in_child(case: &str, conf: &str) -> bool {
    if !wanted() {
        return false;
    }
    let dir = std::env::temp_dir().join(format!("reader-scan-sane-{}-{case}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("dll.conf"), "test\n").unwrap();
    std::fs::write(dir.join("test.conf"), conf).unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["sane::child", "--exact", "--ignored", "--nocapture", "--test-threads=1"])
        .env(CHILD, case)
        .env("SANE_CONFIG_DIR", &dir)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // The hang guard: a minute, for something that takes a fraction of a second. SANE's thread
    // helper cancels the test backend's reader thread asynchronously as each page ends, and a
    // cancel landing while the old reader still holds glibc's malloc free-list lock leaves it
    // held, so the next page's reader blocks in malloc and sane_read waits on its pipe for ever
    // (cores show it: 3 in 5000 runs at four times as many busy threads as cores). Without the
    // guard the whole test run would hang.
    let end = std::time::Instant::now() + Duration::from_secs(60);
    while child.try_wait().unwrap().is_none() {
        if std::time::Instant::now() > end {
            let _ = child.kill();
            let _ = std::fs::remove_dir_all(&dir);
            panic!("{case}: SANE's test backend hung (its reader thread blocked in malloc, a libsane bug under heavy load)");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = child.wait_with_output().unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let _ = std::fs::remove_dir_all(&dir);
    if text.contains("SANE-SKIP") {
        assert!(!std::env::var_os("READER_SANE_REQUIRED").is_some_and(|v| v == "1"), "READER_SANE_REQUIRED=1, and SANE or its test backend isn't installed");
        eprintln!("skipped: SANE or its test backend isn't installed");
        return false;
    }
    assert!(out.status.success() && text.contains(&format!("SANE-RAN {case}")), "{case}:\n{text}");
    true
}

#[test]
fn the_test_backend_lists_scans_a_feeder_and_the_glass() {
    in_child("scan", "number_of_devices 1\nmode Gray\nresolution 50.0\n");
}

#[test]
fn a_jam_reported_by_sane_is_a_paper_jam() {
    in_child("jam", "number_of_devices 1\nread-status-code \"SANE_STATUS_JAMMED\"\n");
}

/// The cases, run in a child (see `in_child`).
#[test]
#[ignore]
fn child() {
    let Ok(case) = std::env::var(CHILD) else { return };
    let b = sane::Backend::new();
    let mut found = Vec::new();
    if Backend::discover(&b, Duration::from_secs(60), &Cancel::new(), &mut |d| found.push(d)).is_err() {
        println!("SANE-SKIP");
        return;
    }
    let Some(test) = found.into_iter().find(|d| d.id.key().starts_with("test:")) else {
        println!("SANE-SKIP");
        return;
    };
    let mut d = Backend::open(&b, &test.id).unwrap();
    let run = |d: &mut dyn Device, s: &Settings| {
        let mut ev = Vec::new();
        let r = d.scan(s, &Cancel::new(), &mut |e| ev.push(e));
        (ev.into_iter().filter_map(|e| if let Event::Page(p) = e { Some(p) } else { None }).collect::<Vec<_>>(), r)
    };
    match case.as_str() {
        "scan" => {
            let caps = d.capabilities().unwrap();
            let (glass, feeder) = (caps.source(Source::Flatbed).unwrap(), caps.source(Source::Feeder).unwrap());
            assert!(glass.colour_modes.contains(&ColourMode::Grey) && glass.colour_modes.contains(&ColourMode::Colour), "{caps:?}");
            assert!(glass.resolutions.contains(&300) && !feeder.duplex, "{caps:?}");
            assert_eq!(d.status().unwrap().feeder, Some(Feeder::Unknown));
            // The test backend's feeder holds ten sheets, then has none.
            let (pages, r) = run(d.as_mut(), &Settings { source: Source::Feeder, colour: ColourMode::Grey, dpi: 50, ..Settings::default() });
            assert_eq!((r, pages.len()), (Ok(Done { pages: 10 }), 10));
            let p = &pages[0];
            assert_eq!((p.image.format, p.dpi), (Format::Raw(Pixels::Grey8), [50.0, 50.0]));
            assert_eq!(p.image.data.len(), (p.image.width * p.image.height) as usize);
            // 80 × 100 mm (its default area) at 50 dpi.
            assert!((p.image.width as i32 - 157).abs() <= 1 && (p.image.height as i32 - 197).abs() <= 1, "{:?}", p.image);
            let (pages, r) = run(d.as_mut(), &Settings { colour: ColourMode::Colour, dpi: 50, ..Settings::default() });
            assert_eq!((r, pages.len(), pages[0].image.format), (Ok(Done { pages: 1 }), 1, Format::Raw(Pixels::Rgb8)));
            assert_eq!(pages[0].image.data.len(), (pages[0].image.width * pages[0].image.height * 3) as usize);
        }
        "jam" => {
            let (pages, r) = run(d.as_mut(), &Settings { dpi: 50, ..Settings::default() });
            assert_eq!((r.unwrap_err().code(), pages.len()), ("paper_jam", 0));
        }
        _ => unreachable!(),
    }
    println!("SANE-RAN {case}");
}
