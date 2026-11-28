//! Our eSCL client against the fake scanner: discovery, a feeder of N pages, two-sided, an empty
//! feeder, a jam and a double feed mid-batch (the pages before kept), retries, busy and cancelling.

use crate::escl_fake::{Fake, Script};
use reader_scan::*;
use std::time::Duration;

fn open(f: &Fake) -> Box<dyn Device> {
    let b = escl::Backend::with_retry_delay(Duration::from_millis(1));
    Backend::open(&b, &DeviceId::new("escl", &f.url)).unwrap()
}

fn feeder(duplex: bool) -> Settings {
    Settings { source: Source::Feeder, duplex, ..Settings::default() }
}

/// The run's events and its end.
fn scan(d: &mut dyn Device, s: &Settings) -> (Vec<Event>, Result<Done>) {
    let mut ev = Vec::new();
    let r = d.scan(s, &Cancel::new(), &mut |e| ev.push(e));
    (ev, r)
}

fn pages(ev: &[Event]) -> Vec<&Page> {
    ev.iter().filter_map(|e| if let Event::Page(p) = e { Some(p) } else { None }).collect()
}

fn loaded(sheets: u32) -> Script {
    Script { sheets, reports_feeder: true, ..Script::default() }
}

#[test]
fn capabilities_status_and_its_name() {
    let f = Fake::start(loaded(2));
    let mut d = open(&f);
    assert_eq!((d.info().name.as_str(), d.info().uuid.as_deref()), ("Fake MFP-9000", Some("4509a320-00a0-008f-00b6-002507510eca")));
    let c = d.capabilities().unwrap();
    let (glass, adf) = (c.source(Source::Flatbed).unwrap(), c.source(Source::Feeder).unwrap());
    assert_eq!((glass.resolutions.as_slice(), glass.duplex), ([200, 300, 600].as_slice(), false));
    assert_eq!((adf.duplex, adf.feeder_capacity, adf.colour_modes.len()), (true, Some(50), 2));
    assert_eq!(d.status().unwrap(), Status { state: State::Idle, feeder: Some(Feeder::Loaded) });
}

#[test]
fn a_feeder_of_n_pages_arrives_page_by_page_as_the_scanner_sent_it() {
    let f = Fake::start(Script { not_ready: 2, ..loaded(4) });
    let mut d = open(&f);
    let (ev, r) = scan(d.as_mut(), &feeder(false));
    assert_eq!(r, Ok(Done { pages: 4 }));
    let p = pages(&ev);
    assert_eq!(p.iter().map(|p| (p.page, p.side)).collect::<Vec<_>>(), (0..4).map(|i| (i, Side::Front)).collect::<Vec<_>>());
    // The device's JPEG, byte for byte (no re-encoding), through 503s and chunked bodies.
    assert_eq!(p.iter().map(|p| p.image.data.clone()).collect::<Vec<_>>(), f.pages());
    assert_eq!((p[0].image.format, p[0].image.width, p[0].dpi), (Format::Jpeg, 120, [300.0, 300.0]));
    // Each page announced before it comes, and Done last.
    assert!(matches!(ev[0], Event::PageStarted { page: 0, side: Side::Front }) && matches!(ev[1], Event::Page(_)));
    assert!(matches!(ev.last(), Some(Event::Done(Done { pages: 4 }))));
    // The job's path from Location (its host was broken); status read before the first page.
    let log = f.log();
    let post = log.iter().position(|l| l == "POST /eSCL/ScanJobs").unwrap();
    assert_eq!(log[post + 1], "GET /eSCL/ScannerStatus");
    assert!(log.iter().any(|l| l == "GET /eSCL/ScanJobs/1/NextDocument"));
    assert_eq!(d.status().unwrap().feeder, Some(Feeder::Empty));
}

#[test]
fn two_sided_gives_front_and_back_of_each_sheet() {
    let f = Fake::start(loaded(3));
    let (ev, r) = scan(open(&f).as_mut(), &feeder(true));
    assert_eq!(r, Ok(Done { pages: 6 }));
    let sides: Vec<Side> = pages(&ev).iter().map(|p| p.side).collect();
    assert_eq!(sides, [Side::Front, Side::Back, Side::Front, Side::Back, Side::Front, Side::Back]);
}

#[test]
fn an_empty_feeder_is_no_paper_whether_it_says_so_or_a_job_ends_with_no_page() {
    // It says so: no job is started.
    let f = Fake::start(loaded(0));
    let (ev, r) = scan(open(&f).as_mut(), &feeder(false));
    assert_eq!((r.unwrap_err().code(), ev.len()), ("no_paper", 0));
    assert!(!f.log().iter().any(|l| l.starts_with("POST")), "{:?}", f.log());
    // It doesn't report its feeder: the job "completes" with no page, which is the same.
    let f = Fake::start(Script { sheets: 0, reports_feeder: false, ..Script::default() });
    let (ev, r) = scan(open(&f).as_mut(), &feeder(false));
    assert_eq!((r.unwrap_err().code(), pages(&ev).len()), ("no_paper", 0));
    assert!(f.log().iter().any(|l| l.starts_with("POST")));
}

#[test]
fn a_jam_mid_batch_keeps_the_pages_before_it_and_scanning_again_continues() {
    let f = Fake::start(Script { jam_after: Some(2), ..loaded(5) });
    let mut d = open(&f);
    let (ev, r) = scan(d.as_mut(), &feeder(false));
    let e = r.unwrap_err();
    assert_eq!((e.kind, pages(&ev).len()), (ErrorKind::PaperJam, 2));
    assert!(e.message.contains("after page 2"), "{e}");
    assert!(!ev.iter().any(|e| matches!(e, Event::Done(_))));
    assert_eq!(d.status().unwrap().feeder, Some(Feeder::Jam));
    // Cleared, the rest of the stack comes.
    f.clear();
    let (ev, r) = scan(d.as_mut(), &feeder(false));
    assert_eq!((r, pages(&ev).len()), (Ok(Done { pages: 3 }), 3));
}

#[test]
fn a_double_feed_stops_the_run_with_the_pages_before_it() {
    let f = Fake::start(Script { double_after: Some(1), ..loaded(4) });
    let (ev, r) = scan(open(&f).as_mut(), &feeder(false));
    assert_eq!((r.unwrap_err().code(), pages(&ev).len()), ("double_feed", 1));
}

#[test]
fn the_glass_gives_one_page_and_a_busy_scanner_says_so() {
    let f = Fake::start(loaded(0));
    let (ev, r) = scan(open(&f).as_mut(), &Settings::default());
    assert_eq!((r, pages(&ev).len()), (Ok(Done { pages: 1 }), 1));
    let f = Fake::start(Script { busy: true, ..loaded(3) });
    assert_eq!(scan(open(&f).as_mut(), &feeder(false)).1.unwrap_err().code(), "scanner_busy");
}

#[test]
fn a_resolution_it_lacks_is_its_nearest_with_a_warning() {
    let f = Fake::start(loaded(1));
    let (ev, r) = scan(open(&f).as_mut(), &Settings { dpi: 250, ..feeder(false) });
    assert!(r.is_ok());
    assert!(ev.iter().any(|e| matches!(e, Event::Warning(w) if w.kind == WarningKind::SettingChanged && w.message.contains("300 dpi"))), "{ev:?}");
}

#[test]
fn cancelling_mid_page_stops_the_scanner_and_keeps_the_pages_so_far() {
    // The fake holds the second page once it's asked for, until the test lets it go; the cancel
    // comes in between. No clock: whatever the machine's load, the cancel lands mid-page.
    let f = Fake::start(Script { hold_page: Some(1), ..loaded(5) });
    let mut d = open(&f);
    let cancel = Cancel::new();
    let (r, got) = std::thread::scope(|s| {
        let run = s.spawn(|| {
            let mut got = 0;
            let r = d.scan(&feeder(false), &cancel, &mut |e| got += matches!(e, Event::Page(_)) as u32);
            (r, got)
        });
        assert!(f.wait_page_requests(2), "the second page was asked for");
        cancel.cancel();
        let out = run.join().unwrap();
        f.release();
        out
    });
    assert_eq!((r.unwrap_err().kind, got), (ErrorKind::Cancelled, 1));
    assert!(f.log().iter().any(|l| l == "DELETE /eSCL/ScanJobs/1"), "{:?}", f.log());
}

#[test]
fn an_address_typed_in_is_found_and_one_with_nothing_there_is_offline() {
    let f = Fake::start(loaded(1));
    let d = escl::probe(&format!("127.0.0.1:{}", f.port)).unwrap();
    assert_eq!((d.name.as_str(), d.id.key()), ("Fake MFP-9000", f.url.as_str()));
    // A port nothing listens on.
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    assert_eq!(escl::probe(&format!("127.0.0.1:{free}")).unwrap_err().code(), "scanner_offline");
}

#[test]
fn discovered_over_dns_sd() {
    let f = Fake::start(loaded(1));
    let daemon = mdns_sd::ServiceDaemon::new().unwrap();
    let txt = [("rs", "eSCL"), ("ty", "Fake MFP-9000"), ("uuid", "4509a320-00a0-008f-00b6-002507510eca"), ("cs", "color,grayscale"), ("is", "platen,adf"), ("duplex", "T")];
    let name = format!("Fake MFP {}", f.port);
    let info = mdns_sd::ServiceInfo::new("_uscan._tcp.local.", &name, "fake-mfp.local.", "127.0.0.1", f.port, &txt[..]).unwrap();
    daemon.register(info).unwrap();
    let (cancel, mut hit) = (Cancel::new(), None);
    let b = escl::Backend::new();
    // The hang guard; found within a second or two.
    Backend::discover(&b, Duration::from_secs(60), &cancel.clone(), &mut |d| {
        if d.address.as_deref() == Some("127.0.0.1") && d.id.key().contains(&format!(":{}/", f.port)) {
            hit = Some(d);
            cancel.cancel();
        }
    })
    .unwrap();
    let _ = daemon.shutdown();
    let d = hit.expect("the fake scanner was found");
    assert_eq!((d.name.as_str(), d.uuid.as_deref(), d.id.key()), ("Fake MFP-9000", Some("4509a320-00a0-008f-00b6-002507510eca"), f.url.as_str()));
    assert!(open(&f).capabilities().is_ok());
}
