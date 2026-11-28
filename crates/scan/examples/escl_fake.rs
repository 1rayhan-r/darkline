//! The tests' fake eSCL scanner as a program, for driving the app against a scanner over real
//! HTTP (headless checks and real windows): it prints its URL, then serves until killed. Pages are
//! the JPEGs in `--pages DIR` (in name order, in turn), or small drawn ones. Paper is handled from
//! outside with `POST /control` (`load=N`, `clear`, `jam=N`, `double=N`, `busy=0|1`).
//!   cargo run --release -p reader-scan --example escl_fake -- [--port N] [--sheets N] [--jam N]
//!       [--double N] [--busy] [--ms N] [--pages DIR]

#[path = "../tests/it/escl_fake.rs"]
#[allow(dead_code)]
mod escl_fake;

use std::sync::Arc;
use std::time::Duration;

fn main() {
    let mut script = escl_fake::Script { sheets: 3, reports_feeder: true, ..Default::default() };
    let mut args = std::env::args().skip(1);
    let mut port = 0u16;
    while let Some(a) = args.next() {
        let mut n = || args.next().and_then(|v| v.parse::<u64>().ok()).unwrap_or_else(|| panic!("{a} needs a number"));
        match a.as_str() {
            "--port" => port = n() as u16,
            "--sheets" => script.sheets = n() as u32,
            "--jam" => script.jam_after = Some(n() as u32),
            "--double" => script.double_after = Some(n() as u32),
            "--ms" => script.page_time = Duration::from_millis(n()),
            "--busy" => script.busy = true,
            "--pages" => {
                let dir = args.next().expect("--pages needs a folder");
                let mut files: Vec<_> = std::fs::read_dir(&dir).expect("--pages folder").flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"))).collect();
                files.sort();
                script.images = Arc::new(files.iter().map(|f| std::fs::read(f).expect("a page")).collect());
            }
            _ => panic!("unknown argument {a}"),
        }
    }
    let fake = escl_fake::Fake::start_on(port, script);
    println!("{}", fake.url);
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}
