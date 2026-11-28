// cargo run --release -p reader-scan --example escl_fake -- [--port N] [--pages N] [--empty-feeder] [--jam-at N] [--double-feed-at N] [--busy] [--offline-after N] [--hold N] [--images DIR]

#[path = "../dev/escl_fake.rs"]
#[allow(dead_code)]
mod escl_fake;

use std::sync::Arc;

fn main() {
    let mut script = escl_fake::Script { sheets: 3, reports_feeder: true, ..Default::default() };
    let mut port = 0u16;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut n = || args.next().and_then(|v| v.parse::<u32>().ok()).unwrap_or_else(|| panic!("{a} needs a number"));
        match a.as_str() {
            "--port" => port = n() as u16,
            "--pages" => script.sheets = n(),
            "--empty-feeder" => script.sheets = 0,
            "--jam-at" => script.jam_after = Some(n()),
            "--double-feed-at" => script.double_after = Some(n()),
            "--busy" => script.busy = true,
            "--offline-after" => script.offline_after = Some(n()),
            "--hold" => script.hold_page = Some(n()),
            "--images" => {
                let dir = args.next().expect("--images needs a folder");
                let mut files: Vec<_> = std::fs::read_dir(&dir).expect("--images folder").flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"))).collect();
                files.sort();
                script.images = Arc::new(files.iter().map(|f| std::fs::read(f).expect("a page")).collect());
            }
            _ => panic!("unknown argument {a}"),
        }
    }
    let fake = escl_fake::Fake::start_on(port, script);
    println!("{}", fake.url);
    loop {
        std::thread::park();
    }
}
