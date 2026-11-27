//! Where a page goes on a sheet of paper: one function for every platform that lays pages out
//! itself (the macOS print view, the Linux and later Android print-ready PDFs, the Windows
//! drawing), so "fit" and "actual size" mean the same everywhere.

/// How a page is scaled onto the paper.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scale {
    /// Pages that fit the paper print at their size; larger ones shrink to the printable area
    /// (the default: forms and labels keep their size, nothing is cut).
    Shrink,
    /// Every page scaled up or down to the printable area.
    Fit,
    /// Every page at its size, centred on the paper; what is past the paper is cut.
    Actual,
    /// Every page at this percentage of its size, centred on the paper.
    Percent(f64),
}

/// A sheet of paper: its size and the margins the printer can't print in, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sheet {
    pub width: f64,
    pub height: f64,
    /// Left, top, right, bottom.
    pub margins: [f64; 4],
    pub scale: Scale,
    /// Turn pages whose orientation differs from the paper's a quarter turn, always the same way
    /// (counter-clockwise, as IPP's `landscape`), so two-sided printing keeps its edge.
    pub auto_rotate: bool,
}

impl Sheet {
    pub fn new(width: f64, height: f64) -> Sheet {
        Sheet { width, height, margins: [0.0; 4], scale: Scale::Shrink, auto_rotate: true }
    }

    /// The paper named `name` (`a4`, `letter`, …), portrait, in points.
    pub fn paper(name: &str) -> Option<(f64, f64)> {
        let mm = |w: f64, h: f64| Some((w * 72.0 / 25.4, h * 72.0 / 25.4));
        match name.to_ascii_lowercase().as_str() {
            "a3" => mm(297.0, 420.0),
            "a4" => mm(210.0, 297.0),
            "a5" => mm(148.0, 210.0),
            "b5" => mm(176.0, 250.0),
            "letter" => Some((612.0, 792.0)),
            "legal" => Some((612.0, 1008.0)),
            "tabloid" | "ledger" => Some((792.0, 1224.0)),
            _ => None,
        }
    }

    /// The printable area: x, y, width, height, from the paper's bottom-left.
    pub fn printable(&self) -> [f64; 4] {
        let [l, t, r, b] = self.margins.map(|m| m.max(0.0));
        let w = (self.width - l - r).max(1.0);
        let h = (self.height - t - b).max(1.0);
        [l, b, w, h]
    }
}

/// Where a page lands on a sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub scale: f64,
    /// Turned a quarter counter-clockwise (its top to the paper's left edge).
    pub rotated: bool,
    /// The placed page: x, y, width, height on the sheet (points from the bottom-left).
    pub rect: [f64; 4],
}

impl Placement {
    /// From the page (points from its displayed bottom-left, y up) to the sheet (the same):
    /// `[a b c d e f]` as PDF's `cm` and CoreGraphics take it.
    pub fn matrix(&self) -> [f64; 6] {
        let s = self.scale;
        let [x, y, w, _] = self.rect;
        if self.rotated { [0.0, s, -s, 0.0, x + w, y] } else { [s, 0.0, 0.0, s, x, y] }
    }
}

/// Place a page of `page` points (width, height as displayed) on `sheet`.
pub fn place(page: (f64, f64), sheet: &Sheet) -> Placement {
    let (pw, ph) = (page.0.max(1e-3), page.1.max(1e-3));
    let [ax, ay, aw, ah] = sheet.printable();
    let differs = |w: f64, h: f64| (w - h).abs() > 0.5;
    let rotated = sheet.auto_rotate && differs(pw, ph) && differs(sheet.width, sheet.height) && (pw > ph) != (sheet.width > sheet.height);
    let (w, h) = if rotated { (ph, pw) } else { (pw, ph) };
    let fit = (aw / w).min(ah / h);
    // Half a point of slack: a page "the size of the paper" often isn't to the last decimal.
    let fits_paper = w <= sheet.width + 0.5 && h <= sheet.height + 0.5;
    let (scale, in_area) = match sheet.scale {
        Scale::Fit => (fit, true),
        Scale::Shrink if fits_paper => (1.0, false),
        Scale::Shrink => (fit.min(1.0), true),
        Scale::Actual => (1.0, false),
        Scale::Percent(p) => ((p / 100.0).clamp(0.01, 100.0), false),
    };
    // Scaled to the printable area: centred in it. At its own size: centred on the paper, so a
    // page the size of the paper lands exactly on it whatever the margins.
    let (cx, cy) = if in_area { (ax + aw / 2.0, ay + ah / 2.0) } else { (sheet.width / 2.0, sheet.height / 2.0) };
    let (sw, sh) = (w * scale, h * scale);
    Placement { scale, rotated, rect: [cx - sw / 2.0, cy - sh / 2.0, sw, sh] }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(m: [f64; 6], x: f64, y: f64) -> (f64, f64) {
        (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
    }

    /// A small deterministic generator (no test dependency for it).
    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
        fn range(&mut self, a: f64, b: f64) -> f64 {
            a + (b - a) * self.next()
        }
    }

    #[test]
    fn a_page_the_size_of_the_paper_prints_at_its_size() {
        let mut s = Sheet::new(612.0, 792.0);
        s.margins = [18.0, 12.0, 18.0, 36.0];
        let p = place((612.0, 792.0), &s);
        assert_eq!(p.scale, 1.0);
        assert!(!p.rotated);
        assert_eq!(p.rect, [0.0, 0.0, 612.0, 792.0]);
        // Within half a point too.
        assert_eq!(place((612.3, 792.2), &s).scale, 1.0);
    }

    #[test]
    fn shrink_only_shrinks_and_fit_fills() {
        let mut s = Sheet::new(595.0, 842.0);
        s.margins = [10.0; 4];
        // A4 page on Letter: taller than the paper, shrinks to the printable area.
        let l = Sheet { margins: [18.0; 4], ..Sheet::new(612.0, 792.0) };
        let p = place((595.0, 842.0), &l);
        assert!((p.scale - (792.0 - 36.0) / 842.0).abs() < 1e-9);
        // A small page: shrink keeps it, fit enlarges it.
        assert_eq!(place((200.0, 300.0), &s).scale, 1.0);
        let f = place((200.0, 300.0), &Sheet { scale: Scale::Fit, ..s });
        assert!((f.scale - (822.0f64 / 300.0).min(575.0 / 200.0)).abs() < 1e-9);
        assert_eq!(place((2000.0, 3000.0), &Sheet { scale: Scale::Actual, ..s }).scale, 1.0);
        assert_eq!(place((200.0, 300.0), &Sheet { scale: Scale::Percent(50.0), ..s }).scale, 0.5);
    }

    #[test]
    fn landscape_pages_turn_counter_clockwise() {
        let s = Sheet::new(612.0, 792.0);
        let p = place((792.0, 612.0), &s);
        assert!(p.rotated);
        assert_eq!(p.scale, 1.0);
        let m = p.matrix();
        // The page's top-left corner goes to the paper's bottom-left: its top is at the left edge.
        let (x, y) = apply(m, 0.0, 612.0);
        assert!(x.abs() < 1e-9 && y.abs() < 1e-9, "{x} {y}");
        // The page's bottom-left corner to the paper's bottom-right.
        let (x, y) = apply(m, 0.0, 0.0);
        assert!((x - 612.0).abs() < 1e-9 && y.abs() < 1e-9);
        // Off: no turn, shrunk instead.
        let q = place((792.0, 612.0), &Sheet { auto_rotate: false, ..s });
        assert!(!q.rotated && q.scale < 1.0);
        // Square pages and square paper never turn.
        assert!(!place((500.0, 500.0), &s).rotated);
        assert!(!place((792.0, 612.0), &Sheet::new(600.0, 600.0)).rotated);
    }

    /// For random pages, papers and margins: every placement stays inside the printable area
    /// when it was scaled to it, is centred, keeps its aspect, and turns only to match the paper.
    #[test]
    fn placements_hold_for_random_sizes() {
        let mut r = Lcg(7);
        for _ in 0..20_000 {
            let page = (r.range(10.0, 4000.0), r.range(10.0, 4000.0));
            let mut s = Sheet::new(r.range(100.0, 1500.0), r.range(100.0, 1500.0));
            s.margins = [r.range(0.0, 40.0), r.range(0.0, 40.0), r.range(0.0, 40.0), r.range(0.0, 40.0)];
            s.scale = match (r.next() * 4.0) as u32 {
                0 => Scale::Shrink,
                1 => Scale::Fit,
                2 => Scale::Actual,
                _ => Scale::Percent(r.range(10.0, 300.0)),
            };
            s.auto_rotate = r.next() < 0.7;
            let p = place(page, &s);
            let [ax, ay, aw, ah] = s.printable();
            let [x, y, w, h] = p.rect;
            let (pw, ph) = if p.rotated { (page.1, page.0) } else { page };
            assert!((w / h - pw / ph).abs() < 1e-6 * (pw / ph).max(1.0), "aspect kept");
            assert!((w - pw * p.scale).abs() < 1e-6 && (h - ph * p.scale).abs() < 1e-6);
            let in_area = matches!(s.scale, Scale::Fit) || (s.scale == Scale::Shrink && p.scale < 1.0);
            if in_area {
                assert!(x >= ax - 1e-6 && y >= ay - 1e-6 && x + w <= ax + aw + 1e-6 && y + h <= ay + ah + 1e-6, "inside the printable area");
                assert!(((x + w / 2.0) - (ax + aw / 2.0)).abs() < 1e-6 && ((y + h / 2.0) - (ay + ah / 2.0)).abs() < 1e-6, "centred");
            } else {
                assert!(((x + w / 2.0) - s.width / 2.0).abs() < 1e-6 && ((y + h / 2.0) - s.height / 2.0).abs() < 1e-6, "centred on the paper");
            }
            if s.scale == Scale::Actual {
                assert_eq!(p.scale, 1.0);
            }
            if s.scale == Scale::Shrink {
                assert!(p.scale <= 1.0);
            }
            if p.rotated {
                assert!(s.auto_rotate && (page.0 > page.1) != (s.width > s.height));
            }
            // The matrix maps the page's corners onto the placed rectangle.
            let m = p.matrix();
            for (cx, cy) in [(0.0, 0.0), (page.0, 0.0), (0.0, page.1), (page.0, page.1)] {
                let (u, v) = apply(m, cx, cy);
                assert!(u >= x - 1e-6 && u <= x + w + 1e-6 && v >= y - 1e-6 && v <= y + h + 1e-6);
            }
        }
    }
}
