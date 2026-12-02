//! Colour-agnostic text-suppressed coarse silhouette page proposer and 1D colour step-contrast
//! verifier (pure Rust, 0 MB weights).
//!
//! Downsamples the 320-wide working (Y, Cb, Cr) planes 4x to ~80x106 so printed text disappears
//! into smooth paper, then proposes rotation-free quads from:
//!   (1) multi-level luminance masks (bright-on-dark and dark-on-light),
//!   (2) blue-yellow (Cb) and red-green (Cr) chroma masks (exposes white paper on cream/birch
//!       desks where luma contrast is near zero, e.g. SmartDoc bg04/bg05), and
//!   (3) colour distance from the frame's outer border median.
//!
//! Every candidate quad is refined by a 1D normal 3D-colour step-contrast search (±10 px) on the
//! full 320-wide working planes and gated strictly on step strength, direction consistency,
//! exterior-colour penalty, interior colour homogeneity, and border-cut (out-of-frame) checks.

/// Propose and verify the strongest colour-silhouette quad (working-frame pixels, TL TR BR BL
/// clockwise). `cb` and `cr` may be empty for luma-only callers.
#[allow(clippy::too_many_arguments)]
pub(crate) fn find_silhouette(
    y_blur: &[u8],
    cb_blur: &[u8],
    cr_blur: &[u8],
    gx: &[i16],
    gy: &[i16],
    w: usize,
    h: usize,
    paper: u8,
) -> Option<[f32; 8]> {
    if w < 64 || h < 64 {
        return None;
    }
    let has_chroma = cb_blur.len() == w * h && cr_blur.len() == w * h;
    let (cw, ch) = (w / 4, h / 4);

    // 1. 4x area decimation + 2x box3 -> text-suppressed coarse planes (~80x106).
    let cy = smooth_coarse(y_blur, w, h, cw, ch);
    let ccb = if has_chroma { smooth_coarse(cb_blur, w, h, cw, ch) } else { vec![128u8; cw * ch] };
    let ccr = if has_chroma { smooth_coarse(cr_blur, w, h, cw, ch) } else { vec![128u8; cw * ch] };

    // Build scalar candidate maps to threshold for silhouettes:
    //   - coarse Y (bright and dark)
    //   - coarse Cb and Cr (both polarities, catches white paper on warm wood/birch!)
    //   - coarse colour distance from frame border median (catches arbitrary coloured docs!)
    let mut scalar_maps: Vec<(Vec<u8>, bool)> = Vec::with_capacity(6);
    scalar_maps.push((cy.clone(), true));

    let p90_y = percentile(&cy, 90).max(1) as f32;
    let p25_y = percentile(&cy, 25);
    if p90_y - p25_y as f32 >= 40.0 {
        scalar_maps.push((cy.clone(), false));
    }

    if has_chroma {
        // Compute frame border median (Y, Cb, Cr) as background reference.
        let (mut by, mut bcb, mut bcr) = (Vec::new(), Vec::new(), Vec::new());
        for x in 0..cw {
            for &y in &[0, 1, ch - 2, ch - 1] {
                let k = y * cw + x;
                by.push(cy[k]);
                bcb.push(ccb[k]);
                bcr.push(ccr[k]);
            }
        }
        for y in 2..ch - 2 {
            for &x in &[0, 1, cw - 2, cw - 1] {
                let k = y * cw + x;
                by.push(cy[k]);
                bcb.push(ccb[k]);
                bcr.push(ccr[k]);
            }
        }
        let bg_y = median_u8(&mut by) as f32;
        let bg_cb = median_u8(&mut bcb) as f32;
        let bg_cr = median_u8(&mut bcr) as f32;

        let mut cdist = vec![0u8; cw * ch];
        let mut ch_only = vec![0u8; cw * ch];
        for k in 0..cw * ch {
            let dy = (cy[k] as f32 - bg_y).abs();
            let dcb = (ccb[k] as f32 - bg_cb).abs();
            let dcr = (ccr[k] as f32 - bg_cr).abs();
            let cd = (dy * dy + (3.5 * dcb).powi(2) + (3.5 * dcr).powi(2)).sqrt();
            cdist[k] = cd.min(255.0) as u8;
            let co = ((3.5 * dcb).powi(2) + (3.5 * dcr).powi(2)).sqrt();
            ch_only[k] = co.min(255.0) as u8;
        }
        scalar_maps.push((cdist, true));
        scalar_maps.push((ch_only, true));
        scalar_maps.push((ccb.clone(), true));
        scalar_maps.push((ccb.clone(), false));
        scalar_maps.push((ccr.clone(), true));
        scalar_maps.push((ccr.clone(), false));
    }

    let mut cands: Vec<[[f32; 2]; 4]> = Vec::with_capacity(48);
    let mut mask = vec![0u8; cw * ch];
    let mut visited = vec![false; cw * ch];
    let mut queue = Vec::with_capacity(cw * ch / 2);

    for (map_idx, (map, bright)) in scalar_maps.iter().enumerate() {
        let (otsu_t, spread) = otsu_u8(map);
        if spread < 6.0 && map_idx >= 2 {
            continue;
        }
        let thrs: Vec<u8> = if map_idx == 0 {
            vec![paper, otsu_t, percentile(map, 60), percentile(map, 75)]
        } else if *bright {
            vec![otsu_t, percentile(map, 65), percentile(map, 78)]
        } else {
            vec![otsu_t, percentile(map, 30), percentile(map, 20)]
        };

        for thr in thrs {
            for (m, &v) in mask.iter_mut().zip(map) {
                *m = if *bright { (v > thr) as u8 } else { (v < thr) as u8 };
            }
            let closed = morph_close(&mask, cw, ch);
            visited.fill(false);
            let min_px = (cw * ch) * 5 / 100;
            let max_px = (cw * ch) * 90 / 100;

            for sy in 1..ch - 1 {
                for sx in 1..cw - 1 {
                    let start = sy * cw + sx;
                    if closed[start] == 0 || visited[start] {
                        continue;
                    }
                    queue.clear();
                    queue.push((sx, sy));
                    visited[start] = true;
                    let mut head = 0;
                    let mut border_hits = 0usize;
                    let mut perim_pts: Vec<[f32; 2]> = Vec::new();
                    while head < queue.len() {
                        let (x, y) = queue[head];
                        head += 1;
                        let on_edge = x == 0 || y == 0 || x + 1 == cw || y + 1 == ch;
                        if on_edge {
                            border_hits += 1;
                        }
                        let mut is_b = on_edge;
                        for (nx, ny) in [
                            (x.wrapping_sub(1), y),
                            (x + 1, y),
                            (x, y.wrapping_sub(1)),
                            (x, y + 1),
                        ] {
                            if nx < cw && ny < ch {
                                let ni = ny * cw + nx;
                                if closed[ni] != 0 {
                                    if !visited[ni] {
                                        visited[ni] = true;
                                        queue.push((nx, ny));
                                    }
                                } else {
                                    is_b = true;
                                }
                            }
                        }
                        if is_b {
                            perim_pts.push([(x as f32 + 0.5) * 4.0, (y as f32 + 0.5) * 4.0]);
                        }
                    }
                    let area_px = queue.len();
                    if area_px < min_px || area_px > max_px || perim_pts.len() < 16 {
                        continue;
                    }
                    if border_hits > 2 {
                        continue;
                    }
                    let hull = convex_hull(&perim_pts);
                    if hull.len() < 4 {
                        continue;
                    }
                    let hull_a = poly_area(&hull) / 16.0;
                    if hull_a < 1.0 || (area_px as f32) / hull_a < 0.80 {
                        continue;
                    }
                    if let Some(q) = max_area_quad(&hull) {
                        push_dedup(&mut cands, order_cw(q));
                    }
                    if let Some(q) = min_area_rect_quad(&hull) {
                        push_dedup(&mut cands, order_cw(q));
                    }
                }
            }
        }
    }

    if cands.is_empty() {
        return None;
    }

    let frame_a = (w * h) as f32;
    let mut best: Option<(f32, [[f32; 2]; 4])> = None;

    for raw_q in cands {
        if !valid_quad(&raw_q, w as f32, h as f32) {
            continue;
        }
        let Some(ev) = refine_and_verify(
            y_blur,
            if has_chroma { Some((cb_blur, cr_blur)) } else { None },
            gx,
            gy,
            (&cy, &ccb, &ccr),
            w,
            h,
            cw,
            ch,
            p90_y,
            raw_q,
        ) else {
            continue;
        };
        if !valid_quad(&ev.quad, w as f32, h as f32) {
            continue;
        }
        // Strict negative rejection gates:
        // - All 4 sides must show real colour step contrast (with consistent direction);
        // - Strong Sobel alignment along sides;
        // - Low exterior-same-colour fraction (not an interior box/table);
        // - High interior colour homogeneity (rejects sofas, cushions, bookshelves, fabrics);
        // - Border-corner guard (rejects out-of-frame pages).
        if !ev.dir_ok
            || ev.step_worst < 0.50
            || ev.step_3rd < 0.72
            || ev.step_mean < 0.80
            || ev.edge_mean < 0.54
            || ev.ext_same > 0.20
            || ev.homo < 0.75
        {
            continue;
        }
        if border_corners(&ev.quad, w as f32, h as f32) >= 1 {
            continue;
        }
        let a = poly_area(&ev.quad);
        let score = ev.step_mean * (0.4 + 0.6 * ev.edge_mean) * (a / frame_a).sqrt() * ev.homo * (1.0 - 0.5 * ev.ext_same);
        if best.is_none_or(|b| score > b.0) {
            best = Some((score, ev.quad));
        }
    }

    best.map(|(_, q)| [q[0][0], q[0][1], q[1][0], q[1][1], q[2][0], q[2][1], q[3][0], q[3][1]])
}

struct Eval {
    quad: [[f32; 2]; 4],
    step_worst: f32,
    step_3rd: f32,
    step_mean: f32,
    edge_mean: f32,
    dir_ok: bool,
    ext_same: f32,
    homo: f32,
}

#[allow(clippy::too_many_arguments)]
fn refine_and_verify(
    y_blur: &[u8],
    chroma: Option<(&[u8], &[u8])>,
    gx: &[i16],
    gy: &[i16],
    coarse: (&[u8], &[u8], &[u8]),
    w: usize,
    h: usize,
    cw: usize,
    ch: usize,
    p90_y: f32,
    q: [[f32; 2]; 4],
) -> Option<Eval> {
    let (mx, my) = (
        (q[0][0] + q[1][0] + q[2][0] + q[3][0]) * 0.25,
        (q[0][1] + q[1][1] + q[2][1] + q[3][1]) * 0.25,
    );
    // Weighted 3D colour vector [Y, 3.5*Cb, 3.5*Cr] so chroma steps of 7-10 count like luma steps of 25-35.
    let col = |x: f32, y: f32| -> Option<[f32; 3]> {
        if x < 0.0 || y < 0.0 || x >= w as f32 || y >= h as f32 {
            return None;
        }
        let k = y as usize * w + x as usize;
        let yv = y_blur[k] as f32;
        if let Some((cb, cr)) = chroma {
            Some([yv, cb[k] as f32 * 3.5, cr[k] as f32 * 3.5])
        } else {
            Some([yv, 0.0, 0.0])
        }
    };

    // Estimate the mean inside-minus-outside 3D colour vector across all 4 sides of the proposal.
    let (mut dv, mut dn) = ([0.0f32; 3], 0.0f32);
    for i in 0..4 {
        let (a, b) = (q[i], q[(i + 1) % 4]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = dx.hypot(dy).max(1.0);
        let (mut nx, mut ny) = (-dy / len, dx / len);
        if nx * (mx - a[0]) + ny * (my - a[1]) < 0.0 {
            (nx, ny) = (-nx, -ny);
        }
        for k in 0..8 {
            let t = 0.15 + 0.70 * k as f32 / 7.0;
            let (x, y) = (a[0] + dx * t, a[1] + dy * t);
            if let (Some(inn), Some(out)) = (col(x + nx * 6.0, y + ny * 6.0), col(x - nx * 6.0, y - ny * 6.0)) {
                for c in 0..3 {
                    dv[c] += inn[c] - out[c];
                }
                dn += 1.0;
            }
        }
    }
    if dn < 8.0 {
        return None;
    }
    let dlen = (dv[0] * dv[0] + dv[1] * dv[1] + dv[2] * dv[2]).sqrt();
    if dlen / dn < 10.0 {
        return None;
    }
    let dir = [dv[0] / dlen, dv[1] / dlen, dv[2] / dlen];

    // 1. Refine each side by 1D normal search maximizing directional 3D colour step contrast (±10 px).
    let mut lines = [[0.0f32; 3]; 4];
    for i in 0..4 {
        let (a, b) = (q[i], q[(i + 1) % 4]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = dx.hypot(dy).max(1.0);
        let (mut nx, mut ny) = (-dy / len, dx / len);
        if nx * (mx - a[0]) + ny * (my - a[1]) < 0.0 {
            (nx, ny) = (-nx, -ny);
        }
        let mut pts: Vec<(f32, f32, f32)> = Vec::with_capacity(28);
        for k in 0..28 {
            let t = 0.08 + 0.84 * k as f32 / 27.0;
            let (bx, by) = (a[0] + dx * t, a[1] + dy * t);
            let mut best_s = (0.0f32, 0.0f32, 0.0f32);
            for s in -10..=10 {
                let (x, y) = (bx + nx * s as f32, by + ny * s as f32);
                let (Some(i3), Some(i6), Some(o3), Some(o6)) = (
                    col(x + nx * 3.0, y + ny * 3.0),
                    col(x + nx * 6.0, y + ny * 6.0),
                    col(x - nx * 3.0, y - ny * 3.0),
                    col(x - nx * 6.0, y - ny * 6.0),
                ) else {
                    continue;
                };
                let step = (0..3)
                    .map(|c| 0.5 * ((i3[c] + i6[c]) - (o3[c] + o6[c])) * dir[c])
                    .sum::<f32>();
                if step > best_s.0 {
                    best_s = (step, x, y);
                }
            }
            if best_s.0 >= 14.0 {
                pts.push((best_s.1, best_s.2, best_s.0));
            }
        }
        let fallback = [nx, ny, nx * a[0] + ny * a[1]];
        let l1 = fit_tls(&pts).unwrap_or(fallback);
        let inliers: Vec<(f32, f32, f32)> = pts
            .into_iter()
            .filter(|&(x, y, _)| (l1[0] * x + l1[1] * y - l1[2]).abs() <= 2.5)
            .collect();
        lines[i] = fit_tls(&inliers).unwrap_or(l1);
    }

    let rq = [
        meet(lines[3], lines[0])?,
        meet(lines[0], lines[1])?,
        meet(lines[1], lines[2])?,
        meet(lines[2], lines[3])?,
    ];
    let rq = order_cw(rq);
    if !valid_quad(&rq, w as f32, h as f32) {
        return None;
    }

    // 2. Verify all 4 refined sides on directional colour step, Sobel alignment, and exterior-same.
    let (rmx, rmy) = (
        (rq[0][0] + rq[1][0] + rq[2][0] + rq[3][0]) * 0.25,
        (rq[0][1] + rq[1][1] + rq[2][1] + rq[3][1]) * 0.25,
    );
    let mut step_shares = [0.0f32; 4];
    let mut edge_shares = [0.0f32; 4];
    let mut ext_same = 0u32;
    let mut ext_tot = 0u32;

    for i in 0..4 {
        let (a, b) = (rq[i], rq[(i + 1) % 4]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = dx.hypot(dy).max(1.0);
        let (mut nx, mut ny) = (-dy / len, dx / len);
        if nx * (rmx - a[0]) + ny * (rmy - a[1]) < 0.0 {
            (nx, ny) = (-nx, -ny);
        }
        let (mut sh, mut eh, mut n) = (0u32, 0u32, 0u32);
        for k in 0..24 {
            let t = 0.08 + 0.84 * k as f32 / 23.0;
            let (x, y) = (a[0] + dx * t, a[1] + dy * t);
            let (Some(i4), Some(i7), Some(o4), Some(o7)) = (
                col(x + nx * 4.0, y + ny * 4.0),
                col(x + nx * 7.0, y + ny * 7.0),
                col(x - nx * 4.0, y - ny * 4.0),
                col(x - nx * 7.0, y - ny * 7.0),
            ) else {
                continue;
            };
            n += 1;
            let inn = [0.5 * (i4[0] + i7[0]), 0.5 * (i4[1] + i7[1]), 0.5 * (i4[2] + i7[2])];
            let out = [0.5 * (o4[0] + o7[0]), 0.5 * (o4[1] + o7[1]), 0.5 * (o4[2] + o7[2])];
            let proj = (0..3).map(|c| (inn[c] - out[c]) * dir[c]).sum::<f32>();
            if proj >= 16.0 {
                sh += 1;
            }
            if let Some(o12) = col(x - nx * 12.0, y - ny * 12.0) {
                ext_tot += 1;
                let dist = ((inn[0] - o12[0]).powi(2) + (inn[1] - o12[1]).powi(2) + (inn[2] - o12[2]).powi(2)).sqrt();
                if dist <= 12.0 {
                    ext_same += 1;
                }
            }
            let hit = (-1..=1).any(|o| {
                let (ex, ey) = (x + nx * o as f32, y + ny * o as f32);
                ex >= 1.0 && ey >= 1.0 && ex < (w - 1) as f32 && ey < (h - 1) as f32 && {
                    let (ix, iy) = (ex as usize, ey as usize);
                    let kk = iy * w + ix;
                    let (mut vx, mut vy) = (gx[kk] as f32, gy[kk] as f32);
                    let mut best_m = vx.abs() + vy.abs();
                    if let Some((cb, cr)) = chroma {
                        for ch in [cb, cr] {
                            let q = |xx: usize, yy: usize| ch[yy * w + xx] as i32;
                            let cgx = ((q(ix + 1, iy - 1) + 2 * q(ix + 1, iy) + q(ix + 1, iy + 1) - q(ix - 1, iy - 1) - 2 * q(ix - 1, iy) - q(ix - 1, iy + 1)) * 3) as f32;
                            let cgy = ((q(ix - 1, iy + 1) + 2 * q(ix, iy + 1) + q(ix + 1, iy + 1) - q(ix - 1, iy - 1) - 2 * q(ix, iy - 1) - q(ix + 1, iy - 1)) * 3) as f32;
                            let m = cgx.abs() + cgy.abs();
                            if m > best_m {
                                best_m = m;
                                vx = cgx;
                                vy = cgy;
                            }
                        }
                    }
                    best_m >= 40.0 && (vx * nx + vy * ny).abs() >= 0.78 * (vx * vx + vy * vy).sqrt()
                }
            });
            eh += hit as u32;
        }
        if n < 8 {
            return None;
        }
        step_shares[i] = sh as f32 / n as f32;
        edge_shares[i] = eh as f32 / n as f32;
    }

    // 3. Interior coarse-plane colour homogeneity & paper brightness check.
    let (cy, ccb, ccr) = coarse;
    let (mut sy, mut scb, mut scr) = (Vec::with_capacity(100), Vec::with_capacity(100), Vec::with_capacity(100));
    for gy_i in 0..10 {
        let v = 0.12 + 0.76 * (gy_i as f32 + 0.5) / 10.0;
        for gx_i in 0..10 {
            let u = 0.12 + 0.76 * (gx_i as f32 + 0.5) / 10.0;
            let x = (1.0 - u) * (1.0 - v) * rq[0][0] + u * (1.0 - v) * rq[1][0] + u * v * rq[2][0] + (1.0 - u) * v * rq[3][0];
            let y = (1.0 - u) * (1.0 - v) * rq[0][1] + u * (1.0 - v) * rq[1][1] + u * v * rq[2][1] + (1.0 - u) * v * rq[3][1];
            let (cx, cy_i) = ((x / 4.0) as usize, (y / 4.0) as usize);
            if cx < cw && cy_i < ch {
                let k = cy_i * cw + cx;
                sy.push(cy[k] as f32);
                scb.push(ccb[k] as f32 * 3.5);
                scr.push(ccr[k] as f32 * 3.5);
            }
        }
    }
    if sy.len() < 40 {
        return None;
    }
    let std_of = |arr: &[f32]| -> (f32, f32) {
        let m = arr.iter().sum::<f32>() / arr.len() as f32;
        let v = arr.iter().map(|&x| (x - m).powi(2)).sum::<f32>() / arr.len() as f32;
        (m, v.sqrt())
    };
    let (my_in, std_y) = std_of(&sy);
    let (mcb_in, std_cb) = std_of(&scb);
    let (mcr_in, std_cr) = std_of(&scr);
    let col_std = (std_y * std_y + std_cb * std_cb + std_cr * std_cr).sqrt();
    let homo = (1.0 - col_std / 60.0).clamp(0.0, 1.0);
    // Paper neutrality & brightness check: white/cream/yellowed/pastel paper is bright and low-chroma;
    // rejects vivid orange tables, royal-blue knit cloth, and dark sofas while letting crisp
    // coloured/dark documents pass if all 4 edges are razor-sharp.
    let chroma_sat = (mcb_in / 3.5 - 128.0).abs() + (mcr_in / 3.5 - 128.0).abs();
    let paper_like = my_in / p90_y >= 0.78 && chroma_sat <= 22.0 && (chroma.is_some() || homo >= 0.78);
    let crisp_doc = step_shares.iter().all(|&s| s >= 0.78) && edge_shares.iter().sum::<f32>() >= 3.0 && homo >= 0.84;
    let dir_ok = paper_like || crisp_doc;

    let mut ss = step_shares;
    ss.sort_by(f32::total_cmp);
    Some(Eval {
        quad: rq,
        step_worst: ss[0],
        step_3rd: ss[1],
        step_mean: step_shares.iter().sum::<f32>() / 4.0,
        edge_mean: edge_shares.iter().sum::<f32>() / 4.0,
        dir_ok,
        ext_same: ext_same as f32 / ext_tot.max(1) as f32,
        homo,
    })
}

fn push_dedup(cands: &mut Vec<[[f32; 2]; 4]>, q: [[f32; 2]; 4]) {
    if cands.len() >= 48 {
        return;
    }
    let dup = cands.iter().any(|c| {
        (0..4).all(|i| (c[i][0] - q[i][0]).abs() < 6.0 && (c[i][1] - q[i][1]).abs() < 6.0)
    });
    if !dup {
        cands.push(q);
    }
}

fn smooth_coarse(src: &[u8], w: usize, _h: usize, cw: usize, ch: usize) -> Vec<u8> {
    let mut c = vec![0u8; cw * ch];
    for cy in 0..ch {
        for cx in 0..cw {
            let mut sum = 0u32;
            for dy in 0..4 {
                let row = (cy * 4 + dy) * w + cx * 4;
                sum += src[row] as u32 + src[row + 1] as u32 + src[row + 2] as u32 + src[row + 3] as u32;
            }
            c[cy * cw + cx] = (sum / 16) as u8;
        }
    }
    box3_small(&box3_small(&c, cw, ch), cw, ch)
}

fn percentile(v: &[u8], p: usize) -> u8 {
    let mut hist = [0u32; 256];
    for &x in v {
        hist[x as usize] += 1;
    }
    let target = v.len() * p / 100;
    let mut acc = 0usize;
    for (i, &c) in hist.iter().enumerate() {
        acc += c as usize;
        if acc >= target {
            return i as u8;
        }
    }
    255
}

fn median_u8(v: &mut [u8]) -> u8 {
    if v.is_empty() {
        return 128;
    }
    let m = v.len() / 2;
    *v.select_nth_unstable(m).1
}

fn otsu_u8(v: &[u8]) -> (u8, f32) {
    let mut hist = [0u64; 256];
    for &p in v {
        hist[p as usize] += 1;
    }
    let total = v.len() as f64;
    let sum: f64 = hist.iter().enumerate().map(|(i, &n)| i as f64 * n as f64).sum();
    let (mut wb, mut sb, mut best, mut t, mut apart) = (0f64, 0f64, 0f64, 128u8, 0f64);
    for (i, &n) in hist.iter().enumerate() {
        wb += n as f64;
        if wb == 0.0 || wb == total {
            continue;
        }
        sb += i as f64 * n as f64;
        let (mb, mf) = (sb / wb, (sum - sb) / (total - wb));
        let b = wb * (total - wb) * (mb - mf).powi(2);
        if b > best {
            (best, t, apart) = (b, i as u8, (mf - mb).abs());
        }
    }
    (t, apart as f32)
}

fn box3_small(src: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h];
    for y in 0..h {
        let (y0, y1) = (y.saturating_sub(1), (y + 1).min(h - 1));
        for x in 0..w {
            let (x0, x1) = (x.saturating_sub(1), (x + 1).min(w - 1));
            let s = src[y0 * w + x0] as u32 + src[y0 * w + x] as u32 + src[y0 * w + x1] as u32
                + src[y * w + x0] as u32 + src[y * w + x] as u32 + src[y * w + x1] as u32
                + src[y1 * w + x0] as u32 + src[y1 * w + x] as u32 + src[y1 * w + x1] as u32;
            out[y * w + x] = (s / 9) as u8;
        }
    }
    out
}

fn morph_close(src: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut dil = vec![0u8; w * h];
    for y in 0..h {
        let (y0, y1) = (y.saturating_sub(1), (y + 1).min(h - 1));
        for x in 0..w {
            let (x0, x1) = (x.saturating_sub(1), (x + 1).min(w - 1));
            let any = (y0..=y1).any(|yy| (x0..=x1).any(|xx| src[yy * w + xx] != 0));
            dil[y * w + x] = any as u8;
        }
    }
    let mut out = vec![0u8; w * h];
    for y in 0..h {
        let (y0, y1) = (y.saturating_sub(1), (y + 1).min(h - 1));
        for x in 0..w {
            let (x0, x1) = (x.saturating_sub(1), (x + 1).min(w - 1));
            let all = (y0..=y1).all(|yy| (x0..=x1).all(|xx| dil[yy * w + xx] != 0));
            out[y * w + x] = all as u8;
        }
    }
    out
}

fn cross(o: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

fn poly_area(pts: &[[f32; 2]]) -> f32 {
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let s: f32 = (0..n).map(|i| pts[i][0] * pts[(i + 1) % n][1] - pts[(i + 1) % n][0] * pts[i][1]).sum();
    s.abs() * 0.5
}

fn convex_hull(pts: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut p = pts.to_vec();
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1])));
    p.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3);
    if p.len() < 3 {
        return p;
    }
    let mut lower: Vec<[f32; 2]> = Vec::new();
    for &pt in &p {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], pt) <= 0.0 {
            lower.pop();
        }
        lower.push(pt);
    }
    let mut upper: Vec<[f32; 2]> = Vec::new();
    for &pt in p.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], pt) <= 0.0 {
            upper.pop();
        }
        upper.push(pt);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn max_area_quad(hull: &[[f32; 2]]) -> Option<[[f32; 2]; 4]> {
    let n = hull.len();
    if n < 4 {
        return None;
    }
    if n == 4 {
        return Some([hull[0], hull[1], hull[2], hull[3]]);
    }
    let step = (n / 36).max(1);
    let h: Vec<[f32; 2]> = hull.iter().step_by(step).copied().collect();
    let m = h.len();
    if m < 4 {
        return None;
    }
    let tri = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| cross(a, b, c).abs() * 0.5;
    let mut best_a = 0.0f32;
    let mut best_q = [h[0], h[1], h[2], h[3]];
    for i in 0..m {
        let mut p = (i + 1) % m;
        let mut q = (i + 3) % m;
        for j in (i + 2)..m {
            if j == m - 1 && i == 0 {
                continue;
            }
            while (p + 1) % m != j && tri(h[i], h[(p + 1) % m], h[j]) >= tri(h[i], h[p], h[j]) {
                p = (p + 1) % m;
            }
            if q == j {
                q = (j + 1) % m;
            }
            while (q + 1) % m != i && tri(h[j], h[(q + 1) % m], h[i]) >= tri(h[j], h[q], h[i]) {
                q = (q + 1) % m;
            }
            let a = tri(h[i], h[p], h[j]) + tri(h[j], h[q], h[i]);
            if a > best_a {
                best_a = a;
                best_q = [h[i], h[p], h[j], h[q]];
            }
        }
    }
    (best_a > 1.0).then_some(best_q)
}

fn min_area_rect_quad(hull: &[[f32; 2]]) -> Option<[[f32; 2]; 4]> {
    let n = hull.len();
    if n < 3 {
        return None;
    }
    let mut best = (f32::MAX, [[0.0f32; 2]; 4]);
    for i in 0..n {
        let (a, b) = (hull[i], hull[(i + 1) % n]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = dx.hypot(dy);
        if len < 1e-3 {
            continue;
        }
        let (ux, uy) = (dx / len, dy / len);
        let (vx, vy) = (-uy, ux);
        let (mut u0, mut u1, mut v0, mut v1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for &p in hull {
            let u = p[0] * ux + p[1] * uy;
            let v = p[0] * vx + p[1] * vy;
            (u0, u1, v0, v1) = (u0.min(u), u1.max(u), v0.min(v), v1.max(v));
        }
        let area = (u1 - u0) * (v1 - v0);
        if area < best.0 {
            let pt = |u: f32, v: f32| [u * ux + v * vx, u * uy + v * vy];
            best = (area, [pt(u0, v0), pt(u1, v0), pt(u1, v1), pt(u0, v1)]);
        }
    }
    (best.0 < f32::MAX).then_some(best.1)
}

fn order_cw(q: [[f32; 2]; 4]) -> [[f32; 2]; 4] {
    let (cx, cy) = (
        (q[0][0] + q[1][0] + q[2][0] + q[3][0]) * 0.25,
        (q[0][1] + q[1][1] + q[2][1] + q[3][1]) * 0.25,
    );
    let mut v = q;
    v.sort_by(|a, b| (a[1] - cy).atan2(a[0] - cx).total_cmp(&(b[1] - cy).atan2(b[0] - cx)));
    let tl = (0..4).min_by(|&a, &b| (v[a][0] + v[a][1]).total_cmp(&(v[b][0] + v[b][1]))).unwrap_or(0);
    std::array::from_fn(|i| v[(tl + i) % 4])
}

fn valid_quad(q: &[[f32; 2]; 4], w: f32, h: f32) -> bool {
    if q.iter().any(|p| !p[0].is_finite() || !p[1].is_finite() || p[0] < -4.0 || p[1] < -4.0 || p[0] > w + 4.0 || p[1] > h + 4.0) {
        return false;
    }
    if !(0..4).all(|i| cross(q[i], q[(i + 1) % 4], q[(i + 2) % 4]) > 0.0) {
        return false;
    }
    let a = poly_area(q);
    if a < 0.05 * w * h || a > 0.94 * w * h {
        return false;
    }
    let side = |i: usize| (q[(i + 1) % 4][0] - q[i][0]).hypot(q[(i + 1) % 4][1] - q[i][1]);
    let s = [side(0), side(1), side(2), side(3)];
    if s.iter().any(|&l| l < 20.0) {
        return false;
    }
    let aspect = (s[0] + s[2]) / (s[1] + s[3]).max(1.0);
    if !(0.38..=2.65).contains(&aspect) {
        return false;
    }
    // Opposite sides of a real perspective page don't differ by > 1.75x.
    if s[0].max(s[2]) > 1.75 * s[0].min(s[2]) || s[1].max(s[3]) > 1.75 * s[1].min(s[3]) {
        return false;
    }
    // Corner angles must be page-like (52..128 deg, |cos| <= 0.62): rejects acute triangles/sofas.
    for i in 0..4 {
        let (prev, cur, next) = (q[(i + 3) % 4], q[i], q[(i + 1) % 4]);
        let (ax, ay) = (prev[0] - cur[0], prev[1] - cur[1]);
        let (bx, by) = (next[0] - cur[0], next[1] - cur[1]);
        let denom = (ax.hypot(ay) * bx.hypot(by)).max(1.0);
        if ((ax * bx + ay * by) / denom).abs() > 0.62 {
            return false;
        }
    }
    true
}

fn border_corners(q: &[[f32; 2]; 4], w: f32, h: f32) -> usize {
    let (mx, my) = (w * 0.022, h * 0.022);
    q.iter()
        .filter(|p| p[0] <= mx || p[1] <= my || p[0] >= w - mx || p[1] >= h - my)
        .count()
}

fn fit_tls(pts: &[(f32, f32, f32)]) -> Option<[f32; 3]> {
    let wsum: f64 = pts.iter().map(|p| p.2 as f64).sum();
    if pts.len() < 4 || wsum < 1e-3 {
        return None;
    }
    let mx = pts.iter().map(|p| p.0 as f64 * p.2 as f64).sum::<f64>() / wsum;
    let my = pts.iter().map(|p| p.1 as f64 * p.2 as f64).sum::<f64>() / wsum;
    let (mut sxx, mut sxy, mut syy) = (0.0f64, 0.0, 0.0);
    for &(x, y, wt) in pts {
        let (dx, dy, wt) = (x as f64 - mx, y as f64 - my, wt as f64);
        sxx += wt * dx * dx;
        sxy += wt * dx * dy;
        syy += wt * dy * dy;
    }
    let ang = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let (c, s) = (-ang.sin() as f32, ang.cos() as f32);
    let rho = c * mx as f32 + s * my as f32;
    Some([c, s, rho])
}

fn meet(a: [f32; 3], b: [f32; 3]) -> Option<[f32; 2]> {
    let det = a[0] * b[1] - a[1] * b[0];
    if det.abs() < 1e-3 {
        return None;
    }
    Some([(a[2] * b[1] - a[1] * b[2]) / det, (a[0] * b[2] - a[2] * b[0]) / det])
}
