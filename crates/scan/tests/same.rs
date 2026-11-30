//! The duplicate check's signature: built a piece a frame (while a page is followed) it's the one
//! built all at once on a frame.

use reader_scan::same::{Build, Signature};

#[test]
fn a_signature_built_a_piece_at_a_time_is_the_same_as_at_once() {
    // A page of words on a desk, 640 x 480.
    let (w, h) = (640, 480);
    let mut luma = vec![60u8; w * h];
    let mut s: u32 = 7;
    for y in 80..420 {
        for x in 160..480 {
            luma[y * w + x] = 215;
        }
    }
    for line in 0..20 {
        let y = 100 + line * 15;
        let mut x = 180;
        while x < 460 {
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let word = 8 + (s >> 16) as usize % 30;
            for yy in y..y + 6 {
                for xx in x..(x + word).min(460) {
                    luma[yy * w + xx] = 40;
                }
            }
            x += word + 6;
        }
    }
    let quad = [0.25, 0.17, 0.75, 0.17, 0.75, 0.87, 0.25, 0.87];
    let whole = Signature::of(&luma, w, h, w, 0, &quad);
    assert!(whole.len() >= 25, "{} corners", whole.len());
    // A few pieces, then the rest when it's wanted; and every piece first.
    let all = Build::new(0).left();
    for first in [3, all] {
        let mut b = Build::new(0);
        for _ in 0..first {
            b.step(&luma, w, h, w, &quad);
        }
        assert_eq!(b.ready(), first == all);
        let built = b.signature(&luma, w, h, w, &quad);
        assert_eq!(format!("{built:?}"), format!("{whole:?}"));
    }
}
