//! The live page detector's tips: what it says when there's no page, and that a tip holds.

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
    (0..30).map(|_| d.look(f, W, H, W, 0).unwrap().tip).last().unwrap()
}

const PAGE: (usize, usize, usize, usize) = (170, 470, 40, 440);

#[test]
fn a_page_found_says_so_at_once() {
    let mut d = Detector::new();
    let s = d.look(&frame(70, 220, PAGE), W, H, W, 0).unwrap();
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
    let tips: Vec<Tip> = (0..40).map(|i| d.look(if i < 20 || i % 2 == 0 { &dark } else { &blurred }, W, H, W, 0).unwrap().tip).collect();
    assert_eq!(tips[19], Tip::Dark);
    assert!(tips[20..].iter().all(|&t| t == Tip::Dark), "{tips:?}");
}
