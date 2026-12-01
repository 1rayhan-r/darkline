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
fn a_plain_desk_says_no_page() {
    // A light desk under a dark monitor (a long straight edge along the top) with a mug on it:
    // light along three edges of the frame, but no page's side with print inside it.
    let mut f = vec![190u8; W * H];
    for y in 0..H {
        for x in 0..W {
            let (dx, dy) = ((x as f32 - 320.0) / 90.0, (y as f32 - 300.0) / 70.0);
            let r = (dx * dx + dy * dy).sqrt();
            f[y * W + x] = if y < 120 { 25 } else if r < 0.8 { 150 } else if r < 1.0 { 60 } else { 190 };
        }
    }
    assert_eq!(tip(&f), Tip::NoPage);
    // Without the mug, the monitor's edge above the middle: no detail there at all, light and
    // dark far apart, yet not a blurred page.
    let f: Vec<u8> = (0..W * H).map(|i| if i / W < 80 { 25 } else { 190 }).collect();
    assert_eq!(tip(&f), Tip::NoPage);
    // Lit from one side, nothing on it: not a page as light as the desk.
    let f: Vec<u8> = (0..W * H).map(|i| (160 + (i % W) * 50 / W) as u8).collect();
    assert_eq!(tip(&f), Tip::NoPage);
}

#[test]
fn a_fabric_isnt_a_page_running_off() {
    // A light, blotchy cloth over the frame's right half, a dark sofa left of its straight edge:
    // light along the frame's edge and an edge with marks inside it, but nothing even as paper.
    let mut s: u32 = 0x2545_f491;
    let blotch: Vec<u8> = (0..W.div_ceil(16) * H.div_ceil(16))
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            140 + (s % 110) as u8
        })
        .collect();
    let f: Vec<u8> = (0..W * H).map(|i| if i % W < 320 { 55 } else { blotch[(i / W / 16) * W.div_ceil(16) + (i % W) / 16] }).collect();
    assert_eq!(tip(&f), Tip::NoPage);
    // A page running off the frame still says so.
    assert_eq!(tip(&frame(60, 220, (300, 700, 40, 440))), Tip::PartlyOut);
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
fn an_open_books_page_held_at_its_outer_corner_is_found() {
    // A thumb over the page's outer bottom corner, as a book's held open (the owner's left pages:
    // their bottom-left under the left thumb; book3's page at 0 to 3 s was never outlined). As it
    // is (a right page) and mirrored (a left page, held at its bottom-left).
    let mut f = book(true);
    for y in 370..H {
        for x in 420..520 {
            if (x as f32 - 470.0).powi(2) / 2500.0 + (y as f32 - 440.0).powi(2) / 4900.0 <= 1.0 {
                f[y * W + x] = 120;
            }
        }
    }
    let want = [170.0 / 640.0, 40.0 / 480.0, 470.0 / 640.0, 40.0 / 480.0, 470.0 / 640.0, 440.0 / 480.0, 170.0 / 640.0, 440.0 / 480.0];
    // Each corner within 3% of the frame's diagonal (the scan corpus's rule: 24 px here).
    let near = |q: [f32; 8], want: [f32; 8]| (0..4).all(|i| ((q[i * 2] - want[i * 2]) * W as f32).hypot((q[i * 2 + 1] - want[i * 2 + 1]) * H as f32) <= 24.0);
    let s = Detector::new().look(&f, W, H, W, 0, 0.0).unwrap();
    assert!(s.quad.is_some_and(|q| near(q, want)), "{s:?}");
    let left: Vec<u8> = f.chunks(W).flat_map(|row| row.iter().rev().copied()).collect();
    let mirrored = [1.0 - want[2], want[3], 1.0 - want[0], want[1], 1.0 - want[6], want[7], 1.0 - want[4], want[5]];
    let s = Detector::new().look(&left, W, H, W, 0, 0.0).unwrap();
    assert!(s.quad.is_some_and(|q| near(q, mirrored)), "{s:?}");
}

/// A book's page over `x0..x1` × `y0..y1` (a line of print every 28 px) with the book block's
/// stacked page edges beside its right side: lighter than the page, 32 px wide at the top, 44 at
/// the bottom (the page lying a little askew on it).
fn page_on_block((x0, x1, y0, y1): (usize, usize, usize, usize), block: u8) -> Vec<u8> {
    let mut f = vec![50u8; W * H];
    for y in y0..y1 {
        for x in x0..x1 {
            let print = (y - y0) % 28 < 3 && y > y0 + 20 && x > x0 + 20 && x + 20 < x1 && (x / 5) % 4 != 0;
            f[y * W + x] = if print { 40 } else { 205 };
        }
        for x in x1..x1 + 32 + 12 * (y - y0) / (y1 - y0) {
            f[y * W + x] = block;
        }
    }
    f
}

#[test]
fn a_books_page_is_outlined_not_its_book_block() {
    // The owner's book3 at 5.5 s: the outline took the block's outer edge for the page's side.
    let want = [120.0 / 640.0, 40.0 / 480.0, 520.0 / 640.0, 40.0 / 480.0, 520.0 / 640.0, 440.0 / 480.0, 120.0 / 640.0, 440.0 / 480.0];
    let s = Detector::new().look(&page_on_block((120, 520, 40, 440), 240), W, H, W, 0, 0.0).unwrap();
    assert!(s.quad.is_some_and(|q| q.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.015)), "{s:?}");
}

#[test]
fn a_page_far_off_is_found_a_strip_isnt() {
    // A sheet across a desk, 6% of the frame; a strip as large (a band of a page's text) is no page.
    let s = Detector::new().look(&frame(70, 220, (260, 380, 160, 320)), W, H, W, 0, 0.0).unwrap();
    assert!(s.quad.is_some() && s.small, "{s:?}");
    let s = Detector::new().look(&frame(70, 220, (170, 470, 210, 270)), W, H, W, 0, 0.0).unwrap();
    assert!(s.quad.is_none(), "{s:?}");
}

/// An open book seen whole on `back`: two pages over `x0..x1` × `y0..y1`, the spine at `spine`
/// (a gutter's shadow 30 levels deep, 16 px either side), lines of print on each page clear of it.
fn spread(back: u8, (x0, x1, y0, y1): (usize, usize, usize, usize), spine: usize) -> Vec<u8> {
    let mut f = vec![back; W * H];
    for y in y0..y1 {
        for x in x0..x1 {
            let d = x.abs_diff(spine);
            let paper = 212 - (30 * 16usize.saturating_sub(d) / 16) as u8;
            let print = (y - y0) % 14 < 3 && y > y0 + 20 && y + 20 < y1 && x > x0 + 20 && x + 20 < x1 && d > 28 && (x / 5) % 4 != 0;
            f[y * W + x] = if print { 40 } else { paper };
        }
    }
    f
}

#[test]
fn an_open_books_page_is_taken_from_its_spread() {
    // The spread off to the left: its right page is the nearer the middle, and the one taken; both
    // pages are kept.
    let mut d = Detector::new();
    let s = d.look(&spread(50, (60, 520, 60, 420), 290), W, H, W, 0, 0.0).unwrap();
    let want = [290.0 / 640.0, 60.0 / 480.0, 520.0 / 640.0, 60.0 / 480.0, 520.0 / 640.0, 420.0 / 480.0, 290.0 / 640.0, 420.0 / 480.0];
    assert!(s.quad.is_some_and(|q| q.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.02)), "{s:?}");
    let pages = d.spread().expect("the spread's pages");
    assert!((pages[0][0] - 60.0 / 640.0).abs() < 0.02 && (pages[0][2] - 290.0 / 640.0).abs() < 0.02, "{pages:?}");
}

#[test]
fn a_sheet_isnt_split_into_pages() {
    // A landscape sheet of print with nothing down its middle but the gaps between words.
    let mut d = Detector::new();
    let s = d.look(&frame(60, 215, (100, 540, 80, 400)), W, H, W, 0, 0.0).unwrap();
    assert!(s.quad.is_some_and(|q| (q[0] - 100.0 / 640.0).abs() < 0.02 && (q[2] - 540.0 / 640.0).abs() < 0.02) && d.spread().is_none(), "{s:?}");
}

#[test]
fn a_page_filling_the_frame_is_found() {
    // Its sides a few pixels in from the frame's edges, nothing round it to be lighter than; its
    // print well inside its margins.
    let mut f = vec![60u8; W * H];
    for y in 6..474 {
        for x in 6..634 {
            let print = (60..420).contains(&y) && (70..570).contains(&x) && (y - 60) % 14 < 3 && (x / 5) % 4 != 0;
            f[y * W + x] = if print { 40 } else { 220 };
        }
    }
    let s = Detector::new().look(&f, W, H, W, 0, 0.0).unwrap();
    assert!(s.quad.is_some_and(|q| q[0] < 0.03 && q[2] > 0.97 && q[1] < 0.03 && q[5] > 0.97), "{s:?}");
}

#[test]
fn a_dark_room_isnt_paper() {
    // A shelf of grey book spines (white titles on them) in a dark room, a lamp's blurred glow at
    // the frame's edge: the spines are the lighter of the frame's two lights, but no paper.
    let mut f = vec![15u8; W * H];
    for y in 0..H {
        for x in 0..W {
            let glow = 230.0 - ((x as f32).powi(2) + (y as f32 - 240.0).powi(2)).sqrt() * 0.7;
            f[y * W + x] = glow.max(15.0) as u8;
        }
    }
    for y in 120..420 {
        for x in 220..520 {
            let title = (x - 220) % 40 > 16 && (x - 220) % 40 < 24 && (y - 120) % 60 < 30;
            f[y * W + x] = if title { 225 } else { 90 };
        }
    }
    // Held a moment, as Auto would see it: never outlined.
    let mut d = Detector::new();
    let seen = run(&[&f], 10, &mut d, 0);
    assert!(seen.iter().all(|s| s.quad.is_none()), "{seen:?}");
}

#[test]
fn a_page_running_off_the_frame_is_not_outlined() {
    // The same page with no facing page and no spine: it runs on past the frame's left edge.
    let s = Detector::new().look(&frame(50, 204, (0, 470, 40, 440)), W, H, W, 0, 0.0).unwrap();
    assert!(s.quad.is_none(), "{s:?}");
}

/// `frames[i % len]` at 30 a second, what the detector made of each.
fn run(frames: &[&[u8]], n: usize, d: &mut Detector, from: usize) -> Vec<reader_scan::detect::Seen> {
    (from..from + n).map(|i| d.look(frames[i % frames.len()], W, H, W, 0, i as f64 / 30.0).unwrap()).collect()
}

#[test]
fn a_page_missed_now_and_then_still_gets_steady() {
    // Missed every other frame with the scene the same (a shade darker: too dark to look at):
    // progress leaks over a missed frame rather than starting again, and steady is only ever a
    // frame that found the page.
    let (seen, missed) = (frame(31, 60, PAGE), frame(28, 60, PAGE));
    assert!(Detector::new().look(&seen, W, H, W, 0, 0.0).unwrap().quad.is_some());
    assert!(Detector::new().look(&missed, W, H, W, 0, 0.0).unwrap().dark);
    let s = run(&[&seen, &missed], 40, &mut Detector::new(), 0);
    assert!(s.iter().any(|s| s.steady), "never steady");
    assert!(s.iter().enumerate().all(|(i, s)| !s.steady || i % 2 == 0), "steady on a held frame");
}

#[test]
fn a_frame_of_jitter_now_and_then_doesnt_start_steady_again() {
    // Every fifth frame the page found 15 px off (a faint spine found elsewhere): it was never
    // steady, the count starting again each time.
    let (here, off) = (frame(70, 220, PAGE), frame(70, 220, (PAGE.0 + 15, PAGE.1 + 15, PAGE.2, PAGE.3)));
    let s = run(&[&here, &here, &here, &here, &off], 30, &mut Detector::new(), 0);
    assert!(s.iter().any(|s| s.steady), "never steady");
}

#[test]
fn a_moving_page_is_never_steady() {
    let pages: Vec<Vec<u8>> = (0..30).map(|i| frame(70, 220, (100 + i * 4, 400 + i * 4, PAGE.2, PAGE.3))).collect();
    let refs: Vec<&[u8]> = pages.iter().map(|p| p.as_slice()).collect();
    assert!(run(&refs, 30, &mut Detector::new(), 0).iter().all(|s| !s.steady));
}

#[test]
fn an_outline_goes_at_once_when_the_page_turns() {
    // Held half a second when lost: during a page turn, it stayed on the next page.
    let (page, turning) = (frame(70, 220, PAGE), frame(150, 160, (0, 640, 0, 480)));
    let mut d = Detector::new();
    run(&[&page], 10, &mut d, 0);
    assert!(run(&[&turning], 1, &mut d, 10)[0].quad.is_none());
}

/// A page of words (lengths and gaps from `seed`) on `back`, over `PAGE`: pages that differ as
/// two pages of a book do, not one pattern shifted.
fn words(back: u8, seed: u32) -> Vec<u8> {
    let mut f = vec![back; W * H];
    let mut s = seed.wrapping_mul(2_654_435_761).max(1);
    let mut next = |n: u32| {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s % n
    };
    for y in PAGE.2..PAGE.3 {
        for x in PAGE.0..PAGE.1 {
            f[y * W + x] = 220;
        }
    }
    for line in (PAGE.2 + 24..PAGE.3 - 24).step_by(16) {
        let mut x = PAGE.0 + 24;
        while x + 8 < PAGE.1 - 24 {
            let word = 6 + next(30) as usize;
            for y in line..line + 6 {
                for xx in x..(x + word).min(PAGE.1 - 24) {
                    f[y * W + xx] = if (xx + y + next(3) as usize).is_multiple_of(5) { 120 } else { 40 };
                }
            }
            x += word + 5 + next(6) as usize;
        }
    }
    f
}

#[test]
fn a_page_taken_isnt_taken_again_until_another_is_there() {
    let (page, next, turning) = (words(70, 1), words(70, 2), frame(150, 160, (0, 640, 0, 480)));
    let mut d = Detector::new();
    assert!(run(&[&page], 15, &mut d, 0).iter().any(|s| s.steady));
    d.taken();
    assert!(run(&[&page], 60, &mut d, 15).iter().all(|s| !s.steady), "the same page again");
    run(&[&turning], 3, &mut d, 75);
    assert!(run(&[&next], 15, &mut d, 78).iter().any(|s| s.steady), "the page after a turn");
}

#[test]
fn the_frame_a_page_turns_on_isnt_steady() {
    // A book's page lies where the last one did: the turn's own frames find a page, sharp and in
    // the same place (here the room behind lit differently: the whole frame changes as in a
    // turn), while the page taken was held a second, its progress counting on unseen. Steady comes
    // only once the new page has been still a while, not on the turn.
    let (page, next, lit) = (words(70, 1), words(70, 2), words(150, 2));
    let mut d = Detector::new();
    assert!(run(&[&page], 15, &mut d, 0).iter().any(|s| s.steady));
    d.taken();
    assert!(run(&[&page], 30, &mut d, 15).iter().all(|s| !s.steady));
    let turn = run(&[&lit, &next], 2, &mut d, 45);
    let after = run(&[&next], 30, &mut d, 47);
    assert!(turn.iter().all(|s| s.quad.is_some() && !s.steady), "steady on the turn: {turn:?}");
    let first = after.iter().position(|s| s.steady).expect("never steady after the turn");
    assert!(first >= 6, "steady {first} frames after the turn");
}

#[test]
fn the_same_page_after_a_jolt_isnt_taken_again() {
    // A hand's jolt is as large a change as a turn; the page after it is the one taken.
    let (page, turning) = (words(70, 1), frame(150, 160, (0, 640, 0, 480)));
    let mut d = Detector::new();
    assert!(run(&[&page], 15, &mut d, 0).iter().any(|s| s.steady));
    d.taken();
    run(&[&turning], 3, &mut d, 15);
    assert!(run(&[&page], 60, &mut d, 18).iter().all(|s| !s.steady), "the same page again");
    run(&[&turning], 3, &mut d, 78);
    assert!(run(&[&words(70, 2)], 15, &mut d, 81).iter().any(|s| s.steady), "the next page");
}

#[test]
fn a_page_taken_as_it_comes_in_isnt_taken_again() {
    // The page comes into view (from dark: a burst of change) and is taken at once, its change
    // still within the half second: that's not a turn, so held still it isn't taken again.
    let (dark, page) = (frame(10, 10, PAGE), frame(70, 220, PAGE));
    let mut d = Detector::new();
    run(&[&dark], 5, &mut d, 0);
    let first = run(&[&page], 30, &mut d, 5).iter().position(|s| s.steady).expect("never steady");
    assert!(first < 14, "steady only at frame {first}: the arrival is out of the window");
    let mut d = Detector::new();
    run(&[&dark], 5, &mut d, 0);
    run(&[&page], first + 1, &mut d, 5);
    d.taken();
    assert!(run(&[&page], 240, &mut d, 6 + first).iter().all(|s| !s.steady), "the same page again");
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
