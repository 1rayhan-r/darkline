//! The ImageCaptureCore backend against the fake eSCL scanner, which ICA reaches as an AirScan
//! scanner: the fake on 127.0.0.1, announced over DNS-SD with `dns-sd -P`. ICA answers only on the
//! main thread's run loop, which the test harness keeps busy, so each test runs its steps in a
//! child: this test binary again, taken over before the harness starts (`child_main`).
//!
//! They talk to the system's ImageCaptureCore and take seconds, so they run only when asked:
//! `READER_ICA_TESTS=1` (`scripts/scan-check-macos.sh`, at merge time); otherwise each returns at
//! once. A test is skipped when ICA doesn't see the fake (no `dns-sd`, no ImageCaptureCore), and
//! fails instead with `READER_ICA_REQUIRED=1` (which also turns them on).
//!
//! No step races a clock: the child waits on events (a page delivered, a read of the fake's
//! status, the fake's request for the next page, which it holds until the child has acted), each
//! with a generous timeout that only fails ("gate timeout").

use crate::escl_fake::{Fake, Script};
use reader_scan::*;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const CHILD: &str = "READER_SCAN_ICA_CHILD";

// Runs as the binary loads, on the main thread, before the test harness's main: in the child
// only, it does the steps and exits.
#[used]
#[unsafe(link_section = "__DATA,__mod_init_func")]
static CHILD_MAIN: extern "C" fn() = child_main;

extern "C" fn child_main() {
    let Ok(spec) = std::env::var(CHILD) else { return };
    let code = std::panic::catch_unwind(|| child(&spec)).unwrap_or(101);
    std::process::exit(code);
}

fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, x| (h ^ *x as u64).wrapping_mul(0x0100_0000_01b3))
}

/// The child: open the scanner `uuid` through ICA and do the steps, one line each on stdout.
fn child(spec: &str) -> i32 {
    let (uuid, steps) = spec.split_once(';').unwrap();
    let say = |s: String| println!("{s}");
    main_loop(|| {
        let ica: Arc<dyn Backend> = Arc::new(ica::Backend::new());
        let mut dev = match Scanners::with(vec![ica]).open(&DeviceId::new("ica", uuid)) {
            Ok(d) => d,
            Err(e) => return say(format!("open {} {}", e.code(), e.message)),
        };
        say(format!("open ok {}", dev.info().id));
        for step in steps.split(',') {
            let parts: Vec<&str> = step.split(':').collect();
            match parts[0] {
                // Every macOS backend at once until ICA has reported the fake: listed once, as
                // ICA's, whether eSCL saw it first (replaced) or after (ignored).
                "listed" => {
                    let c = Cancel::new();
                    let mut seen = false;
                    let found = Scanners::platform().discover(GATE, &c, &mut |d| {
                        if d.id.backend() == "ica" && d.uuid.as_deref().is_some_and(|u| u.eq_ignore_ascii_case(uuid)) {
                            seen = true;
                            c.cancel();
                        }
                    });
                    if !seen {
                        say("gate timeout listed".into());
                    }
                    for d in found.iter().filter(|d| d.uuid.as_deref().is_some_and(|u| u.eq_ignore_ascii_case(uuid))) {
                        say(format!("listed {}", d.id.backend()));
                    }
                }
                "caps" => match dev.capabilities() {
                    Ok(c) => say(format!("caps flatbed={} feeder={} duplex={}", c.source(Source::Flatbed).is_some(), c.source(Source::Feeder).is_some(), c.source(Source::Feeder).is_some_and(|f| f.duplex))),
                    Err(e) => say(format!("caps {}", e.code())),
                },
                "status" => match dev.status() {
                    Ok(s) => say(format!("status {:?} {:?}", s.state, s.feeder)),
                    Err(e) => say(format!("status {}", e.code())),
                },
                // Until the backend says the feeder is loaded (ICA has read the status since
                // paper went in).
                "until-loaded" => {
                    let end = Instant::now() + GATE;
                    loop {
                        if dev.status().is_ok_and(|s| s.feeder == Some(Feeder::Loaded)) {
                            say("loaded".into());
                            break;
                        }
                        if Instant::now() >= end {
                            say("gate timeout until-loaded".into());
                            break;
                        }
                    }
                }
                // Until the fake (port parts[1]) has answered one more read of its status.
                "read" => {
                    let port: u16 = parts[1].parse().unwrap();
                    let from = fake_count(port, "status-reads");
                    if !gate(|| fake_count(port, "status-reads") > from) {
                        say("gate timeout read".into());
                    }
                }
                // Paper (parts[3] sheets) put in the fake (port parts[1]) at its first status read
                // parts[2] ms from now.
                "paper" => {
                    fake_get(parts[1].parse().unwrap(), &format!("paper/{}/{}", parts[2], parts[3]));
                }
                // scan:SOURCE:DUPLEX:CANCEL_AFTER[:PORT]: with a port, the cancel is made while the
                // fake holds the next page (its hold_page), once the scanner has asked for it, and
                // the page is let go after.
                "scan" => {
                    let settings = Settings { source: if parts[1] == "feeder" { Source::Feeder } else { Source::Flatbed }, duplex: parts[2] == "1", ..Settings::default() };
                    let cancel_after: u32 = parts[3].parse().unwrap();
                    let port: Option<u16> = parts.get(4).map(|p| p.parse().unwrap());
                    let cancel = Cancel::new();
                    let mut n = 0;
                    let r = dev.scan(&settings, &cancel, &mut |e| {
                        if let Event::Page(p) = e {
                            say(format!("page {} {:?} {:x}", p.page, p.side, fnv(&p.image.data)));
                            n += 1;
                            if n == cancel_after {
                                if let Some(port) = port
                                    && !gate(|| fake_count(port, "page-requests") > n)
                                {
                                    say("gate timeout next page".into());
                                }
                                cancel.cancel();
                                if let Some(port) = port {
                                    fake_get(port, "release");
                                }
                            }
                        }
                    });
                    match r {
                        Ok(d) => say(format!("result ok {}", d.pages)),
                        Err(e) => {
                            say(format!("result {} {n}", e.code()));
                            if e.kind == ErrorKind::Failed {
                                say(format!("message {}", e.message));
                            }
                        }
                    }
                }
                s => panic!("unknown step {s}"),
            }
        }
    });
    0
}

/// How long a gate waits before the step fails: far longer than anything waited for takes.
const GATE: Duration = Duration::from_secs(30);

/// Until `ready`, or false after `GATE`.
fn gate(mut ready: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + GATE;
    while !ready() {
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

fn fake_count(port: u16, what: &str) -> u32 {
    fake_get(port, what).parse().unwrap_or(0)
}

/// A test endpoint of the fake's (`/test/<what>`), asked over HTTP from the child: its body.
fn fake_get(port: u16, what: &str) -> String {
    use std::io::{Read, Write};
    let Ok(mut c) = std::net::TcpStream::connect(("127.0.0.1", port)) else { return String::new() };
    let _ = c.write_all(format!("GET /test/{what} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes());
    let mut s = String::new();
    let _ = c.read_to_string(&mut s);
    s.rsplit("\r\n\r\n").next().unwrap_or("").trim().to_string()
}

/// A unique UUID and name for each fake this process announces.
fn ident() -> (String, String) {
    static N: AtomicU32 = AtomicU32::new(0);
    let (pid, n) = (std::process::id(), N.fetch_add(1, Ordering::Relaxed));
    (format!("5ca1ab1e-0000-4000-8000-{pid:06x}{n:06x}"), format!("Reader Scan Test {pid}-{n}"))
}

/// Announce `fake` to ICA and run the child's steps against it: its lines, or `None` (skipped)
/// when ICA doesn't see the fake.
fn run(fake: &Fake, uuid: &str, name: &str, steps: &str) -> Option<Vec<String>> {
    let host = format!("{}.local", name.replace(' ', "-").to_lowercase());
    let txt = ["txtvers=1", "vers=2.63", "rs=eSCL", &format!("ty={name}"), "pdl=image/jpeg", "cs=color,grayscale", "is=platen,adf", "duplex=T", &format!("uuid={uuid}")];
    let announce = Command::new("dns-sd").args(["-P", name, "_uscan._tcp", "local", &fake.port.to_string(), &host, "127.0.0.1"]).args(txt).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    let Ok(mut announce) = announce else { return skip("no dns-sd to announce the fake scanner".into()) };
    let _slot = slot();
    let mut child = Command::new(std::env::current_exe().unwrap()).env(CHILD, format!("{uuid};{steps}")).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().unwrap();
    // Hang guard: the child's own waits end well within this.
    let pid = child.id();
    let guard = std::thread::spawn(move || {
        let end = Instant::now() + Duration::from_secs(90);
        while Instant::now() < end {
            std::thread::sleep(Duration::from_millis(200));
            // SAFETY: probing our own child (signal 0 sends nothing).
            if unsafe { libc::kill(pid as i32, 0) } != 0 {
                return;
            }
        }
        // SAFETY: our own child, still running.
        unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    });
    let lines: Vec<String> = BufReader::new(child.stdout.take().unwrap()).lines().map_while(std::result::Result::ok).collect();
    let _ = child.wait();
    let _ = guard.join();
    let _ = announce.kill();
    let _ = announce.wait();
    if lines.first().is_none_or(|l| !l.starts_with("open ok ")) {
        return skip(format!("ImageCaptureCore didn't open the fake scanner ({:?}); the fake heard {:?}", lines.first(), fake.log()));
    }
    Some(lines)
}

/// At most `SLOTS` children talk to ICA at once on this machine, whatever runs the tests: with
/// three test processes at once under load (27 sessions with ICA), ICA failed to open some
/// sessions and lost a run's pages; nine at once, one process, never did.
fn slot() -> std::fs::File {
    const SLOTS: u32 = 4;
    let end = Instant::now() + Duration::from_secs(600);
    loop {
        for n in 0..SLOTS {
            let path = std::env::temp_dir().join(format!("reader-scan-ica-test-slot-{n}.lock"));
            if let Ok(f) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path)
                && f.try_lock().is_ok()
            {
                return f;
            }
        }
        assert!(Instant::now() < end, "no ICA test slot free in ten minutes");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Whether the ICA tests run (see the top).
fn wanted() -> bool {
    let on = |k: &str| std::env::var_os(k).is_some_and(|v| v == "1");
    on("READER_ICA_TESTS") || on("READER_ICA_REQUIRED")
}

/// A test that can't run here: skipped, or failed with `READER_ICA_REQUIRED=1`.
fn skip(why: String) -> Option<Vec<String>> {
    if std::env::var_os("READER_ICA_REQUIRED").is_some_and(|v| v == "1") {
        panic!("READER_ICA_REQUIRED=1, and {why}");
    }
    eprintln!("skipped: {why}");
    None
}

fn hashes(f: &Fake) -> Vec<String> {
    f.pages().iter().map(|p| format!("{:x}", fnv(p))).collect()
}

fn loaded(sheets: u32) -> Script {
    Script { sheets, reports_feeder: true, ..Script::default() }
}

#[test]
fn a_feeder_and_the_glass_as_the_scanner_sent_them_listed_once() {
    if !wanted() {
        return;
    }
    let (uuid, name) = ident();
    let f = Fake::start_as(loaded(3), &uuid);
    let Some(out) = run(&f, &uuid, &name, "listed,caps,status,scan:flatbed:0:0,scan:feeder:0:0") else { return };
    let h = hashes(&f);
    let expect = [
        format!("open ok ica:{}", uuid.to_uppercase()),
        "listed ica".into(),
        "caps flatbed=true feeder=true duplex=true".into(),
        "status Idle Some(Loaded)".into(),
        format!("page 0 Front {}", h[0]),
        "result ok 1".into(),
        format!("page 0 Front {}", h[1]),
        format!("page 1 Front {}", h[2]),
        format!("page 2 Front {}", h[3]),
        "result ok 3".into(),
    ];
    assert_eq!(out, expect, "{:?}", f.log());
}

#[test]
fn two_sided_then_the_empty_feeder_is_no_paper() {
    if !wanted() {
        return;
    }
    let (uuid, name) = ident();
    let f = Fake::start_as(loaded(2), &uuid);
    let Some(out) = run(&f, &uuid, &name, "scan:feeder:1:0,scan:feeder:0:0") else { return };
    let h = hashes(&f);
    assert_eq!(out.get(1..), Some(&[format!("page 0 Front {}", h[0]), format!("page 1 Back {}", h[1]), format!("page 2 Front {}", h[2]), format!("page 3 Back {}", h[3]), "result ok 4".into(), "result no_paper 0".into()][..]), "{out:?} {:?}", f.log());
    assert_eq!(f.log().iter().filter(|l| *l == "POST /eSCL/ScanJobs").count(), 1, "no job for the empty feeder: {:?}", f.log());
}

#[test]
fn an_empty_feeder_is_no_paper_not_a_run_of_no_pages() {
    if !wanted() {
        return;
    }
    let (uuid, name) = ident();
    let f = Fake::start_as(loaded(0), &uuid);
    let Some(out) = run(&f, &uuid, &name, "status,scan:feeder:0:0") else { return };
    assert_eq!(out.get(1..), Some(&["status Idle Some(Empty)".to_string(), "result no_paper 0".into()][..]), "{out:?} {:?}", f.log());
    assert!(!f.log().iter().any(|l| l == "POST /eSCL/ScanJobs"), "{:?}", f.log());
}

#[test]
fn paper_put_in_after_an_empty_feeder_is_scanned_next_time() {
    if !wanted() {
        return;
    }
    let (uuid, name) = ident();
    let f = Fake::start_as(loaded(0), &uuid);
    let Some(out) = run(&f, &uuid, &name, "scan:feeder:0:0") else { return };
    assert_eq!(out.get(1..), Some(&["result no_paper 0".to_string()][..]), "{out:?} {:?}", f.log());
    f.load(2);
    let Some(out) = run(&f, &uuid, &name, "status,scan:feeder:0:0") else { return };
    let h = hashes(&f);
    assert_eq!(out.get(1..), Some(&["status Idle Some(Loaded)".to_string(), format!("page 0 Front {}", h[0]), format!("page 1 Front {}", h[1]), "result ok 2".into()][..]), "{out:?} {:?}", f.log());
}

#[test]
fn trouble_ica_has_no_words_for_is_a_scanner_error_with_the_scanners_words() {
    if !wanted() {
        return;
    }
    // A double feed comes from ICA as "Check the document feeder for errors.": not a kind it can
    // tell, so scanner_error, its words the message, and the pages before it kept.
    let (uuid, name) = ident();
    let f = Fake::start_as(Script { double_after: Some(2), ..loaded(4) }, &uuid);
    let Some(out) = run(&f, &uuid, &name, "scan:feeder:0:0") else { return };
    let h = hashes(&f);
    assert_eq!(out.get(1..4), Some(&[format!("page 0 Front {}", h[0]), format!("page 1 Front {}", h[1]), "result scanner_error 2".into()][..]), "{out:?} {:?}", f.log());
    assert!(out.get(4).is_some_and(|m| m.starts_with("message ") && m.contains("Check the document feeder for errors.")), "{out:?}");
}

#[test]
fn paper_put_in_while_open_is_scanned_once_ica_has_seen_it() {
    if !wanted() {
        return;
    }
    // Empty at opening; paper put in; once ICA has read the status (the backend says loaded), the
    // scan takes it. (Whether the scan waits for ICA's first read just after opening is decided
    // by ica::paper, tested on its own: when ICA reads is its own business.)
    let (uuid, name) = ident();
    let f = Fake::start_as(loaded(0), &uuid);
    let Some(out) = run(&f, &uuid, &name, &format!("caps,paper:{}:0:2,until-loaded,scan:feeder:0:0", f.port)) else { return };
    let h = hashes(&f);
    assert_eq!(out.get(2..), Some(&["loaded".to_string(), format!("page 0 Front {}", h[0]), format!("page 1 Front {}", h[1]), "result ok 2".into()][..]), "{out:?} {:?}", f.log());
}

#[test]
fn an_empty_feeder_after_a_status_read_is_no_paper_with_no_job() {
    if !wanted() {
        return;
    }
    let (uuid, name) = ident();
    let f = Fake::start_as(loaded(0), &uuid);
    let Some(out) = run(&f, &uuid, &name, &format!("read:{},scan:feeder:0:0", f.port)) else { return };
    assert_eq!(out.get(1..), Some(&["result no_paper 0".to_string()][..]), "{out:?} {:?}", f.log());
    assert!(!f.log().iter().any(|l| l == "POST /eSCL/ScanJobs"), "{:?}", f.log());
}

#[test]
fn a_cancel_stops_the_run_and_the_pages_before_it_stand() {
    if !wanted() {
        return;
    }
    // The cancel comes while the fake holds the second page, which the scanner asked for; ICA
    // fetches it once let go, and the backend doesn't hand it over.
    let (uuid, name) = ident();
    let f = Fake::start_as(Script { hold_page: Some(1), ..loaded(2) }, &uuid);
    let Some(out) = run(&f, &uuid, &name, &format!("scan:feeder:0:1:{}", f.port)) else { return };
    assert_eq!(out.get(1..), Some(&[format!("page 0 Front {}", hashes(&f)[0]), "result cancelled 1".into()][..]), "{out:?} {:?}", f.log());
}

#[test]
fn a_jam_is_a_paper_jam_after_the_pages_before_it() {
    if !wanted() {
        return;
    }
    let (uuid, name) = ident();
    let f = Fake::start_as(Script { jam_after: Some(2), ..loaded(4) }, &uuid);
    let Some(out) = run(&f, &uuid, &name, "scan:feeder:0:0") else { return };
    let h = hashes(&f);
    assert_eq!(out.get(1..), Some(&[format!("page 0 Front {}", h[0]), format!("page 1 Front {}", h[1]), "result paper_jam 2".into()][..]), "{out:?} {:?}", f.log());
}
