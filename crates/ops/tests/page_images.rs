//! Moving, resizing and removing the images a page's own content draws: on corpus files (a
//! plain page, a turned one, an image shared between pages, one drawn four times on a page inside
//! clips, one inside a form) and on a small file with what the corpus lacks (an inline image, a
//! form drawn twice on a page and again on another, an image clipped together with other
//! drawing). Each edit is checked by rendering: only the edited image's old and new places
//! change; saves are incremental updates that keep the original bytes, never write the image
//! again, and pass `qpdf --check`. With READER_PDFIUM_LIB set, PDFium renders them too.

use reader_core::{CancelToken, Document, RenderRequest};
use reader_ops::Bytes;
use reader_ops::edit::page_images::{self, PageImage};
use reader_ops::edit::{self, EditDoc, Op, SaveMode, SaveOptions};
use reader_ops::pdf::{Data, Dict, Obj, StreamObj};
use std::sync::Arc;

fn corpus(name: &str) -> Option<Vec<u8>> {
    let dir = std::env::var("READER_CORPUS").ok()?;
    std::fs::read(std::path::Path::new(&dir).join(name)).ok()
}

fn open(b: &[u8]) -> EditDoc {
    edit::open(Arc::new(Bytes::Owned(b.to_vec())), None, None).unwrap()
}

/// An incremental update, asked for: the PDF spec's file would be compacted by the save policy
/// (it has many update sections already).
fn save(d: &EditDoc) -> Vec<u8> {
    d.to_bytes(&SaveOptions { mode: SaveMode::Incremental, ..Default::default() }).unwrap()
}

struct Shot {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

fn render(b: &[u8], page: usize, scale: f64) -> Shot {
    let doc = Document::from_bytes(b.to_vec(), None).unwrap();
    let r = doc.render(&RenderRequest::page(page, scale as f32), &CancelToken::new()).unwrap();
    Shot { w: r.width as usize, h: r.height as usize, px: r.data.to_vec() }
}

/// PDFium's render at the same size, when READER_PDFIUM_LIB points at it.
fn pdfium(b: &[u8], page: usize, w: usize, h: usize) -> Option<Shot> {
    use pdfium_render::prelude::*;
    // Bound once for the process.
    static PDFIUM: std::sync::OnceLock<Option<Pdfium>> = std::sync::OnceLock::new();
    let pdfium = PDFIUM.get_or_init(|| std::env::var("READER_PDFIUM_LIB").ok().map(|lib| Pdfium::new(Pdfium::bind_to_library(lib).expect("load PDFium")))).as_ref()?;
    let doc = pdfium.load_pdf_from_byte_slice(b, None).unwrap();
    let p = doc.pages().get(page as i32).unwrap();
    let bm = p.render_with_config(&PdfRenderConfig::new().set_target_size(w as i32, h as i32)).unwrap();
    Some(Shot { w: bm.width() as usize, h: bm.height() as usize, px: bm.as_rgba_bytes() })
}

fn near(r: &[f64; 4], scale: f64, x: usize, y: usize, pad: f64) -> bool {
    let (x, y) = (x as f64, y as f64);
    x >= r[0] * scale - pad && x <= r[2] * scale + pad && y >= r[1] * scale - pad && y <= r[3] * scale + pad
}

/// Pixels that differ between two renders away from page-space boxes `places`.
fn changed_elsewhere(a: &Shot, b: &Shot, places: &[[f64; 4]], scale: f64) -> usize {
    assert_eq!((a.w, a.h), (b.w, b.h));
    let mut n = 0;
    for y in 0..a.h {
        for x in 0..a.w {
            let i = (y * a.w + x) * 4;
            if (0..3).any(|c| a.px[i + c].abs_diff(b.px[i + c]) > 24) && !places.iter().any(|r| near(r, scale, x, y, 3.0)) {
                n += 1;
            }
        }
    }
    n
}

/// The mean difference between box `ra` of one render and box `rb` of another (same size).
fn looks_alike(a: &Shot, ra: [f64; 4], b: &Shot, rb: [f64; 4], scale: f64) -> f64 {
    let (w, h) = ((((ra[2] - ra[0]) * scale) as usize).saturating_sub(4), (((ra[3] - ra[1]) * scale) as usize).saturating_sub(4));
    let mut sum = 0u64;
    for y in 0..h {
        for x in 0..w {
            let i = ((((ra[1] * scale) as usize + 2 + y) * a.w) + (ra[0] * scale) as usize + 2 + x) * 4;
            let j = ((((rb[1] * scale) as usize + 2 + y) * b.w) + (rb[0] * scale) as usize + 2 + x) * 4;
            sum += (0..3).map(|c| a.px[i + c].abs_diff(b.px[j + c]) as u64).sum::<u64>();
        }
    }
    sum as f64 / (w * h * 3).max(1) as f64
}

/// The share of box `r` that's paper (near white).
fn paper(a: &Shot, r: [f64; 4], scale: f64) -> f64 {
    let (mut white, mut all) = (0, 0);
    for y in (r[1] * scale) as usize + 2..((r[3] * scale) as usize).saturating_sub(2) {
        for x in (r[0] * scale) as usize + 2..((r[2] * scale) as usize).saturating_sub(2) {
            let i = (y * a.w + x) * 4;
            all += 1;
            white += (0..3).all(|c| a.px[i + c] > 235) as usize;
        }
    }
    white as f64 / all.max(1) as f64
}

fn qpdf_check(b: &[u8], name: &str) {
    let path = std::env::temp_dir().join(format!("reader-page-images-{name}-{}.pdf", std::process::id()));
    std::fs::write(&path, b).unwrap();
    if let Ok(o) = std::process::Command::new("qpdf").arg("--check").arg(&path).output() {
        assert!(o.status.success(), "qpdf --check {name}: {}", String::from_utf8_lossy(&o.stdout));
    }
    let _ = std::fs::remove_file(path);
}

/// An incremental update of `base` that doesn't carry these objects again.
fn appended_without(base: &[u8], saved: &[u8], objects: &[&str]) {
    let same = base.iter().zip(saved).take_while(|(a, b)| a == b).count();
    assert!(saved.len() > base.len() && same == base.len(), "not an incremental update: the bytes differ from {same} of {}", base.len());
    let tail = &saved[base.len()..];
    for o in objects {
        let head = format!("\n{o} obj");
        assert!(!tail.windows(head.len()).any(|w| w == head.as_bytes()), "{o} was written again");
    }
}

fn images(d: &EditDoc, page: usize) -> Vec<PageImage> {
    page_images::list(d, page).unwrap()
}

fn offset(r: [f64; 4], dx: f64, dy: f64) -> [f64; 4] {
    [r[0] + dx, r[1] + dy, r[2] + dx, r[3] + dy]
}

fn same(a: [f64; 4], b: [f64; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.05)
}

/// The page's content, parsed.
fn content(d: &EditDoc, page: usize) -> Vec<edit::content::Operation> {
    let pd = d.get_dict(d.page(page).unwrap()).unwrap();
    let mut bytes = Vec::new();
    let parts = match pd.get(b"Contents").map(|c| d.resolve(c)) {
        Some(Obj::Array(a)) => a,
        Some(s) => vec![s],
        None => vec![],
    };
    for p in parts {
        if let Obj::Stream(s) = d.resolve(&p) {
            bytes.extend(d.stream_decoded(&s).unwrap());
            bytes.push(b'\n');
        }
    }
    edit::content::parse(&bytes)
}

/// Move image `index` of page `page` by (dx, dy), and check by rendering (ours, and PDFium's when
/// it's there) that it shows there and nothing else changed; saved as an update of `base` when
/// given.
fn moved_alone(base: Option<&[u8]>, d: &mut EditDoc, page: usize, index: usize, dx: f64, dy: f64, scale: f64) -> Vec<u8> {
    let before = save(d);
    let r = images(d, page)[index].rect;
    let to = offset(r, dx, dy);
    d.apply(Op::MovePageImage { page, index, rect: to }).unwrap();
    assert!(same(images(d, page)[index].rect, to), "{:?} != {to:?}", images(d, page)[index].rect);
    let after = save(d);
    if let Some(base) = base {
        appended_without(base, &after, &[]);
    }
    if let Ok(dir) = std::env::var("READER_TEST_OUT") {
        std::fs::write(format!("{dir}/before-{page}-{index}.pdf"), &before).unwrap();
        std::fs::write(format!("{dir}/after-{page}-{index}.pdf"), &after).unwrap();
    }
    let (a, b) = (render(&before, page, scale), render(&after, page, scale));
    assert_eq!(changed_elsewhere(&a, &b, &[r, to], scale), 0, "page {page}: something else changed");
    let alike = looks_alike(&a, r, &b, to, scale);
    assert!(alike < 16.0, "page {page}: the image doesn't show where it went ({alike:.1})");
    if let (Some(pa), Some(pb)) = (pdfium(&before, page, a.w, a.h), pdfium(&after, page, a.w, a.h)) {
        assert_eq!(changed_elsewhere(&pa, &pb, &[r, to], scale), 0, "page {page}: PDFium sees something else changed");
        let alike = looks_alike(&pa, r, &pb, to, scale);
        assert!(alike < 16.0, "page {page}: PDFium doesn't show the image where it went ({alike:.1})");
    }
    after
}

#[test]
fn a_plain_image_moved_resized_removed_and_undone() {
    let Some(base) = corpus("attention.pdf") else { return };
    let mut d = open(&base);
    let page = 2;
    let r = images(&d, page)[0].rect;
    assert!(images(&d, page)[0].fixed.is_none());
    let original = render(&base, page, 1.0);
    // Into the blank top half of the page (the figure's background is transparent).
    let after = moved_alone(Some(&base), &mut d, page, 0, -150.0, -60.0, 1.0);
    qpdf_check(&after, "plain");
    assert!(d.to_bytes(&SaveOptions::default()).unwrap().starts_with(&base), "the save policy's choice isn't an update");
    appended_without(&base, &after, &["128 0"]);
    // Moved again: its matrix rewritten, not wrapped again.
    let n = content(&d, page).len();
    moved_alone(Some(&base), &mut d, page, 0, 20.0, -10.0, 1.0);
    assert_eq!(content(&d, page).len(), n, "moving again nested the image deeper");
    // Resized by a corner, its shape kept: half the size from the top-left.
    let at = images(&d, page)[0].rect;
    let half = [at[0], at[1], at[0] + (at[2] - at[0]) / 2.0, at[1] + (at[3] - at[1]) / 2.0];
    d.apply(Op::MovePageImage { page, index: 0, rect: half }).unwrap();
    assert!(same(images(&d, page)[0].rect, half));
    let resized = render(&save(&d), page, 1.0);
    assert!(paper(&resized, [half[2] + 2.0, half[3] + 2.0, at[2], at[3]], 1.0) > 0.98, "the old size still shows");
    // Removed: paper where it was; undone four times, the page as it was.
    d.apply(Op::RemovePageImage { page, index: 0 }).unwrap();
    assert!(images(&d, page).is_empty());
    let gone = save(&d);
    qpdf_check(&gone, "removed");
    assert!(paper(&render(&gone, page, 1.0), half, 1.0) > 0.98);
    for _ in 0..4 {
        d.undo().unwrap();
    }
    assert!(same(images(&d, page)[0].rect, r));
    let back = render(&save(&d), page, 1.0);
    assert_eq!(changed_elsewhere(&original, &back, &[], 1.0), 0, "undoing didn't bring the page back");
    // Out of range, no size.
    assert!(d.apply(Op::MovePageImage { page, index: 1, rect: r }).is_err());
    assert!(d.apply(Op::MovePageImage { page, index: 0, rect: [10.0, 10.0, 10.0, 20.0] }).is_err());
}

#[test]
fn on_a_turned_page_in_page_space_as_shown() {
    let Some(base) = corpus("attention.pdf") else { return };
    let mut d = open(&base);
    d.apply(Op::Rotate { pages: vec![2], degrees: 90, absolute: false }).unwrap();
    let r = images(&d, 2)[0].rect;
    // Turned, the figure is wider than tall.
    assert!(r[2] - r[0] > r[3] - r[1], "{r:?}");
    // The page's blank top half is on the right now.
    let after = moved_alone(Some(&base), &mut d, 2, 0, 60.0, -100.0, 0.75);
    qpdf_check(&after, "turned");
}

#[test]
fn an_image_shared_between_pages_moves_on_one() {
    let Some(base) = corpus("scan_harryallen.pdf") else { return };
    let mut d = open(&base);
    let (page, other) = (3, 17);
    let index = images(&d, page).iter().position(|i| i.object.as_deref() == Some("367 0")).unwrap();
    assert!(images(&d, other).iter().any(|i| i.object.as_deref() == Some("367 0")));
    let before_other = render(&base, other, 0.5);
    let others = images(&d, other);
    let r = images(&d, page)[index].rect;
    let to = [r[0] + 40.0, r[1] + 60.0, r[0] + 40.0 + (r[2] - r[0]) * 0.6, r[1] + 60.0 + (r[3] - r[1]) * 0.6];
    d.apply(Op::MovePageImage { page, index, rect: to }).unwrap();
    assert!(same(images(&d, page)[index].rect, to));
    assert_eq!(images(&d, other), others, "the other page's images changed");
    let after = save(&d);
    appended_without(&base, &after, &["367 0", "13 0"]);
    assert_eq!(changed_elsewhere(&before_other, &render(&after, other, 0.5), &[], 0.5), 0, "the other page changed");
    qpdf_check(&after, "shared");
}

/// Word's figures (the PDF spec's page 315): each in a clip of its own, which moves with it; the
/// clip around the page's text stays and bounds where it can go. Two images stacked in one clip
/// can only be removed, one use of an image drawn four times without the others. (The file is
/// encrypted, so saving rewrites it decrypted, as the save policy says.)
#[test]
fn images_in_clips_and_one_of_four_uses() {
    let Some(base) = corpus("pdf32000_2008.pdf") else { return };
    let mut d = open(&base);
    let page = 314;
    let list = images(&d, page);
    assert!(list[0].fixed.is_none(), "{:?}", list[0].fixed);
    let (room, r) = (list[0].room, list[0].rect);
    assert!(room != [0.0, 0.0, 595.2, 841.98] && room[2] - room[0] > r[2] - r[0] + 100.0, "{room:?}");
    let after = moved_alone(None, &mut d, page, 0, 100.0, 0.0, 1.0);
    qpdf_check(&after, "clips");
    let r = images(&d, page)[0].rect;
    let out = [room[2] - 10.0, r[1], room[2] - 10.0 + (r[2] - r[0]), r[3]];
    assert!(d.apply(Op::MovePageImage { page, index: 0, rect: out }).is_err(), "moved out of its room {room:?}");
    let uses: Vec<usize> = list.iter().filter(|i| i.object.as_deref() == Some("65326 0")).map(|i| i.index).collect();
    assert_eq!(uses.len(), 4);
    assert!(list[uses[1]].fixed.is_some());
    let before = save(&d);
    let gone = list[uses[1]].rect;
    d.apply(Op::RemovePageImage { page, index: uses[1] }).unwrap();
    let after = save(&d);
    assert_eq!(changed_elsewhere(&render(&before, page, 1.0), &render(&after, page, 1.0), &[gone], 1.0), 0);
    let now = images(&d, page);
    for (k, &u) in uses.iter().enumerate().filter(|(k, _)| *k != 1) {
        // Indices after the removed one move down by one.
        let at = if k > 1 { u - 1 } else { u };
        assert!(same(now[at].rect, list[u].rect) && now[at].object.as_deref() == Some("65326 0"), "another use changed");
    }
    qpdf_check(&after, "one-of-four");
}

/// The Yosemite map's logo, inside a form with other drawing whose box hugs it: removed on a
/// page-local copy of the form, not moved.
#[test]
fn an_image_inside_a_form() {
    let Some(base) = corpus("bench/map_nps_yosemite.pdf") else { return };
    let mut d = open(&base);
    let list = images(&d, 0);
    let i = list.iter().position(|i| i.in_form).unwrap();
    assert!(list[i].fixed.is_some(), "{:?}", list[i].room);
    let r = list[i].rect;
    assert!(d.apply(Op::MovePageImage { page: 0, index: i, rect: offset(r, -20.0, -20.0) }).is_err());
    d.apply(Op::RemovePageImage { page: 0, index: i }).unwrap();
    assert_eq!(images(&d, 0).len(), 1);
    let after = save(&d);
    appended_without(&base, &after, &["114 0"]);
    let (a, b) = (render(&base, 0, 0.5), render(&after, 0, 0.5));
    assert_eq!(changed_elsewhere(&a, &b, &[r], 0.5), 0, "something else changed");
    assert!(changed_elsewhere(&a, &b, &[], 0.5) > 100, "the logo is still there");
    qpdf_check(&after, "form-removed");
}

// ---- A small file for what the corpus lacks ----

/// Two 300 x 400 pages. Page 1 draws form Fm twice (at 0 and 150 points up) and an inline image;
/// page 2 draws Fm once. Fm paints a blue square and image Im, a 2 x 2 picture (red, green over
/// blue, yellow).
fn small() -> Vec<u8> {
    let inline: &[u8] = b"q 60 0 0 40 200 330 cm BI /W 2 /H 2 /CS /RGB /BPC 8 ID \xe6\x14\x14\x14\xe6\x14\x14\x14\xe6\xe6\xe6\x14 EI Q\n";
    let p1 = [b"q 1 0 0 1 0 0 cm /Fm Do Q q 1 0 0 1 0 150 cm /Fm Do Q\n".as_slice(), inline].concat();
    let p2 = b"/Fm Do\n".to_vec();
    let form = b"0 0 1 rg 10 10 50 50 re f q 80 0 0 60 100 50 cm /Im Do Q\n".to_vec();
    let px: &[u8] = b"\xe6\x14\x14\x14\xe6\x14\x14\x14\xe6\xe6\xe6\x14";
    let stream = |dict: &str, data: &[u8]| [format!("<< {dict} /Length {} >>\nstream\n", data.len()).as_bytes(), data, b"\nendstream"].concat();
    let objs: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 300 400] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Contents 5 0 R /Resources << /XObject << /Fm 6 0 R >> >> >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Contents 8 0 R /Resources << /XObject << /Fm 6 0 R /Im 7 0 R >> >> >>".to_vec(),
        stream("", &p1),
        stream("/Type /XObject /Subtype /Form /BBox [0 0 300 400] /Resources << /XObject << /Im 7 0 R >> >>", &form),
        stream("/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8", px),
        stream("", &p2),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let x = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f\r\n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

#[test]
fn a_form_drawn_twice_and_on_another_page_changes_in_one_place() {
    let base = small();
    let mut d = open(&base);
    let list = images(&d, 0);
    assert_eq!(list.len(), 3);
    assert!(list[0].in_form && list[1].in_form && list[2].inline);
    assert!(list.iter().all(|i| i.fixed.is_none()), "{list:?}");
    let page2 = render(&base, 1, 2.0);
    // The first use's image, moved: a page-local copy of the form; the second use, page 2 and the
    // form's blue square stay.
    let after = moved_alone(Some(&base), &mut d, 0, 0, 120.0, -40.0, 2.0);
    appended_without(&base, &after, &["6 0", "7 0"]);
    assert_eq!(changed_elsewhere(&page2, &render(&after, 1, 2.0), &[], 2.0), 0, "page 2 changed");
    // The second use's image removed, on its own copy.
    let second = images(&d, 0)[1].rect;
    d.apply(Op::RemovePageImage { page: 0, index: 1 }).unwrap();
    let gone = save(&d);
    appended_without(&base, &gone, &["6 0", "7 0"]);
    let (a, b) = (render(&after, 0, 2.0), render(&gone, 0, 2.0));
    assert_eq!(changed_elsewhere(&a, &b, &[second], 2.0), 0);
    assert!(paper(&b, second, 2.0) > 0.98);
    assert_eq!(changed_elsewhere(&page2, &render(&gone, 1, 2.0), &[], 2.0), 0, "page 2 changed");
    qpdf_check(&gone, "small-forms");
}

#[test]
fn an_inline_image_moved_and_removed() {
    let base = small();
    let mut d = open(&base);
    let after = moved_alone(Some(&base), &mut d, 0, 2, 20.0, 150.0, 2.0);
    qpdf_check(&after, "inline");
    let r = images(&d, 0)[2].rect;
    d.apply(Op::RemovePageImage { page: 0, index: 2 }).unwrap();
    assert_eq!(images(&d, 0).len(), 2);
    assert!(paper(&render(&save(&d), 0, 2.0), r, 2.0) > 0.98);
}

/// An image clipped together with other drawing can be removed but not moved.
#[test]
fn clipped_with_other_drawing_is_removed_not_moved() {
    let mut d = open(&small());
    // Page 2 drawn instead as: a clip cutting into the image, around it and a green fill.
    let pid = d.page(1).unwrap();
    let mut pd = d.get_dict(pid).unwrap();
    let data = b"q 0 0 150 150 re W n 0 1 0 rg 0 0 300 300 re f q 80 0 0 60 100 50 cm /Im Do Q Q\n".to_vec();
    let c = d.add(Obj::Stream(Box::new(StreamObj { dict: Dict::new(), data: Data::Bytes(data) })));
    pd.set("Contents", Obj::Ref(c));
    d.set(pid, Obj::Dict(pd));
    let list = images(&d, 1);
    assert_eq!(list.len(), 1);
    assert!(list[0].fixed.as_deref().is_some_and(|f| f.contains("other content")), "{:?}", list[0].fixed);
    let r = list[0].rect;
    assert!(d.apply(Op::MovePageImage { page: 1, index: 0, rect: offset(r, 5.0, 5.0) }).is_err());
    d.apply(Op::RemovePageImage { page: 1, index: 0 }).unwrap();
    assert!(images(&d, 1).is_empty());
    // The green fill stays.
    assert_eq!(content(&d, 1).iter().filter(|o| o.operator == "f").count(), 1);
}
