#![cfg(target_os = "linux")]
//! The SANE backend against SANE's own `test` backend (no hardware, no root), where libsane
//! is installed. SANE reads `SANE_CONFIG_DIR` when it starts, once a process, so each case runs
//! in a child process of this test binary with its own configuration.

use reader_scan::*;
use std::time::Duration;

const CHILD: &str = "READER_SCAN_SANE_CASE";

/// Run `case` in a child with a SANE configuration of just the test backend (and `conf` for it);
/// false when SANE or its test backend isn't installed here.
fn in_child(case: &str, conf: &str) -> bool {
    let dir = std::env::temp_dir().join(format!("reader-scan-sane-{}-{case}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("dll.conf"), "test\n").unwrap();
    std::fs::write(dir.join("test.conf"), conf).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["sane::child", "--exact", "--ignored", "--nocapture", "--test-threads=1"])
        .env(CHILD, case)
        .env("SANE_CONFIG_DIR", &dir)
        .output()
        .unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let _ = std::fs::remove_dir_all(&dir);
    if text.contains("SANE-SKIP") {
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
