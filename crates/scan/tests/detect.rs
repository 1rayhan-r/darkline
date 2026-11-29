//! The live page detector: an open book's page, steady though it's missed every other frame, and
//! as soon at any frame rate, and its tips (what it says when there's no page, and that a tip
//! holds).

use reader_scan::detect::{Detector, Tip};

const W: usize = 640;
const H: usize = 480;

/// A frame of `back`, with a page of `paper` over `x0..x1` × `y0..y1` (lines of dark text on it).
fn frame(back: u8, paper: u8, (x0, x1, y0, y1): (usize, usize, usize, usize)) -> Vec<u8> {
    let mut f = vec![back; W * H];
    for y in y0..y1.min(H) {
        for x in x0..x1.min(W) {
            let text = (y - y0) % 14 < 3 && x > x0 + 20 && x + 20 < x1 && (x / 5) % 4 != 0;
            f[y * W + x] = if text { 40 } else { paper };
        }
    }
    f
}

/// A box blur `r` each way, done twice: a page seen through a moving hand.
fn smear(f: &[u8], r: usize) -> Vec<u8> {
    let mut a = f.to_vec();
    for _ in 0..2 {
        let mut b = a.clone();
        for y in 0..H {
            for x in 0..W {
                let (x0, x1) = (x.saturating_sub(r), (x + r).min(W - 1));
                b[y * W + x] = ((x0..=x1).map(|i| a[y * W + i] as u32).sum::<u32>() / (x1 - x0 + 1) as u32) as u8;
            }
        }
        for y in 0..H {
            for x in 0..W {
                let (y0, y1) = (y.saturating_sub(r), (y + r).min(H - 1));
                a[y * W + x] = ((y0..=y1).map(|i| b[i * W + x] as u32).sum::<u32>() / (y1 - y0 + 1) as u32) as u8;
            }
        }
    }
    a
}

/// The tip after a second (30 frames) of `f`.
fn tip(f: &[u8]) -> Tip {
    let mut d = Detector::new();
    (0..30).map(|i| d.look(f, W, H, W, 0, i as f64 / 30.0).unwrap().tip).last().unwrap()
}

const PAGE: (usize, usize, usize, usize) = (170, 470, 40, 440);

#[test]
fn a_page_found_says_so_at_once() {
    let mut d = Detector::new();
    let s = d.look(&frame(70, 220, PAGE), W, H, W, 0, 0.0).unwrap();
    assert!(s.quad.is_some() && s.tip == Tip::Found, "{s:?}");
}

#[test]
fn no_page_found_says_what_would_help() {
    assert_eq!(tip(&frame(12, 30, PAGE)), Tip::Dark);
    assert_eq!(tip(&smear(&frame(60, 220, PAGE), 40)), Tip::Blurry);
    // A page on a desk nearly as light as it.
    assert_eq!(tip(&frame(185, 205, PAGE)), Tip::LowContrast);
    // Past the frame's right edge.
    assert_eq!(tip(&frame(60, 220, (300, 700, 40, 440))), Tip::PartlyOut);
    // An even frame, a wall.
    assert_eq!(tip(&vec![128; W * H]), Tip::NoPage);
}

#[test]
fn a_tip_holds_until_another_has_lasted() {
    // Dark, then dark and blurred by turns: the tip stays, not one then the other.
    let (dark, blurred) = (frame(12, 30, PAGE), smear(&frame(60, 220, PAGE), 40));
    let mut d = Detector::new();
    let tips: Vec<Tip> = (0..40).map(|i| d.look(if i < 20 || i % 2 == 0 { &dark } else { &blurred }, W, H, W, 0, i as f64 / 30.0).unwrap().tip).collect();
    assert_eq!(tips[19], Tip::Dark);
    assert!(tips[20..].iter().all(|&t| t == Tip::Dark), "{tips:?}");
}

/// An open book's right page (`PAGE`, a little darker), its facing page left of it to the frame's
/// edge (lighter), a crease between them a few levels deep: the page's side at the spine.
fn book(crease: bool) -> Vec<u8> {
    let mut f = frame(50, 204, PAGE);
    for y in PAGE.2..PAGE.3 {
        for x in 0..PAGE.0 {
            f[y * W + x] = if (y - PAGE.2) % 14 < 3 && x > 20 && x + 20 < PAGE.0 && (x / 5) % 4 != 0 { 40 } else { 214 };
        }
        if crease {
            for x in PAGE.0 - 2..PAGE.0 + 2 {
                f[y * W + x] = 196;
            }
        }
    }
    f
}

#[test]
fn an_open_books_page_is_found_by_its_spine() {
    let s = Detector::new().look(&book(true), W, H, W, 0, 0.0).unwrap();
    let want = [170.0 / 640.0, 40.0 / 480.0, 470.0 / 640.0, 40.0 / 480.0, 470.0 / 640.0, 440.0 / 480.0, 170.0 / 640.0, 440.0 / 480.0];
    assert!(s.quad.is_some_and(|q| q.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.02)), "{s:?}");
}

#[test]
fn a_page_running_off_the_frame_is_not_outlined() {
    // The same page with no facing page and no spine: it runs on past the frame's left edge.
    let s = Detector::new().look(&frame(50, 204, (0, 470, 40, 440)), W, H, W, 0, 0.0).unwrap();
    assert!(s.quad.is_none(), "{s:?}");
}

#[test]
fn a_page_missed_every_other_frame_still_gets_steady() {
    // Found, missed (an even frame: held), found, ...: as an open book's page was, never steady
    // before. Steady comes, and only ever on a frame that found the page itself.
    let (page, none) = (frame(70, 220, PAGE), vec![128u8; W * H]);
    let mut d = Detector::new();
    let seen: Vec<_> = (0..40).map(|i| (i % 2 == 0, d.look(if i % 2 == 0 { &page } else { &none }, W, H, W, 0, i as f64 / 30.0).unwrap())).collect();
    assert!(seen.iter().any(|(_, s)| s.steady), "never steady");
    assert!(seen.iter().all(|(found, s)| !s.steady || *found), "steady on a held frame");
    // Two missed in a row start it again.
    let mut d = Detector::new();
    let steady: Vec<bool> = (0..30).map(|i| d.look(if i % 3 == 0 { &page } else { &none }, W, H, W, 0, i as f64 / 30.0).unwrap().steady).collect();
    assert!(!steady.contains(&true), "{steady:?}");
}

/// When a detector shown `f` at `hz` frames a second is first steady, and first tips `tip`
/// (seconds).
fn when(f: &[u8], hz: f64, tip: Tip) -> (Option<f64>, Option<f64>) {
    let mut d = Detector::new();
    let seen: Vec<_> = (0..(hz as usize)).map(|i| (i as f64 / hz, d.look(f, W, H, W, 0, i as f64 / hz).unwrap())).collect();
    (seen.iter().find(|s| s.1.steady).map(|s| s.0), seen.iter().find(|s| s.1.tip == tip).map(|s| s.0))
}

#[test]
fn steady_and_tips_come_as_soon_at_any_frame_rate() {
    // Throttled to save power (15 a second, not 30): auto-capture and tips at the same time.
    let (page, dark) = (frame(70, 220, PAGE), frame(12, 30, PAGE));
    for (f, tip) in [(&page, Tip::Found), (&dark, Tip::Dark)] {
        let (fast, slow) = (when(f, 30.0, tip), when(f, 15.0, tip));
        for (a, b) in [(fast.0, slow.0), (fast.1, slow.1)] {
            assert!(a.zip(b).is_some_and(|(a, b)| (a - b).abs() < 0.04) || (a.is_none() && b.is_none()), "{fast:?} {slow:?}");
        }
    }
    assert!(when(&page, 30.0, Tip::Found).0.is_some_and(|t| (0.2..0.3).contains(&t)));
    // Frames a second apart: none alone makes the page steady.
    let mut d = Detector::new();
    assert!((0..6).all(|i| !d.look(&page, W, H, W, 0, i as f64).unwrap().steady));
}
