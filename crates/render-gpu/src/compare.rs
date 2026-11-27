//! Image comparison for checking the GPU output against the CPU renderer's.

fn luma(d: &[u8]) -> Vec<f32> {
    d.as_chunks::<4>().0.iter().map(|p| 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32).collect()
}

/// Mean SSIM of two RGBA8 images' luminance over 8x8 windows (1.0: identical), and the share
/// of pixels with a colour channel off by more than 48/255.
pub fn ssim(w: u32, h: u32, a: &[u8], b: &[u8]) -> (f64, f64) {
    let (la, lb) = (luma(a), luma(b));
    let (c1, c2) = ((0.01f64 * 255.0).powi(2), (0.03f64 * 255.0).powi(2));
    let (mut sum, mut n) = (0.0, 0usize);
    for by in (0..h.saturating_sub(7)).step_by(8) {
        for bx in (0..w.saturating_sub(7)).step_by(8) {
            let at = |x: u32, y: u32| (y * w + x) as usize;
            let (mut ma, mut mb) = (0.0f64, 0.0f64);
            for y in by..by + 8 {
                for x in bx..bx + 8 {
                    ma += la[at(x, y)] as f64;
                    mb += lb[at(x, y)] as f64;
                }
            }
            ma /= 64.0;
            mb /= 64.0;
            let (mut va, mut vb, mut cov) = (0.0f64, 0.0f64, 0.0f64);
            for y in by..by + 8 {
                for x in bx..bx + 8 {
                    let (da, db) = (la[at(x, y)] as f64 - ma, lb[at(x, y)] as f64 - mb);
                    va += da * da;
                    vb += db * db;
                    cov += da * db;
                }
            }
            let (va, vb, cov) = (va / 63.0, vb / 63.0, cov / 63.0);
            sum += ((2.0 * ma * mb + c1) * (2.0 * cov + c2)) / ((ma * ma + mb * mb + c1) * (va + vb + c2));
            n += 1;
        }
    }
    let off = a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0).filter(|(p, q)| p.iter().zip(q.iter()).take(3).any(|(x, y)| (*x as i32 - *y as i32).abs() > 48)).count();
    (sum / n.max(1) as f64, off as f64 / (w as f64 * h as f64).max(1.0))
}