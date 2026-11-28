//! The print-ready PDF: annotations by their Print flag (the screen unchanged), comments and
//! markups optional, form values drawn, interactive structure gone, the crop box as the page with
//! rotation baked in, pages laid out on paper, layers in their print state, the print
//! permission, pages as images, and edits printed as they are shown. Pixels are checked against
//! our own renders of the source; corpus files are checked with `qpdf --check` when it's there.

use reader_core::{CancelToken, Document, RenderRequest};
use reader_ops::Bytes;
use reader_ops::edit::{self, EditDoc, EncryptOptions, Method, Op, SaveOptions};
use reader_ops::print::{self, PrintOptions, PrintPermission, Scale, Sheet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use crate::common::Tmp;

fn pdf(objs: &[&str]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let x = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f\r\n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

fn stream(s: &str) -> String {
    format!("<< /Length {} >>\nstream\n{s}\nendstream", s.len())
}

fn form(bbox: &str, s: &str) -> String {
    format!("<< /Type /XObject /Subtype /Form /BBox [{bbox}] /Length {} >>\nstream\n{s}\nendstream", s.len())
}

fn open(b: &[u8]) -> EditDoc {
    edit::open(Arc::new(Bytes::Owned(b.to_vec())), None, None).unwrap()
}

fn job(tmp: &Tmp, d: &EditDoc, o: &PrintOptions, name: &str) -> (PathBuf, print::PrintReport) {
    let out = tmp.path(name);
    let r = print::print_document(d, o, &out).unwrap();
    (out, r)
}

fn render(doc: &Document, page: usize, scale: f32, annotations: bool) -> reader_core::Bitmap {
    let mut req = RenderRequest::page(page, scale);
    req.annotations = annotations;
    doc.render(&req, &CancelToken::new()).unwrap()
}

fn px(b: &reader_core::Bitmap, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * b.width + x) * 4) as usize;
    [b.data[i], b.data[i + 1], b.data[i + 2]]
}

/// Share of pixels that differ by more than 48 in any channel.
fn differ(a: &reader_core::Bitmap, b: &reader_core::Bitmap) -> f64 {
    assert_eq!((a.width, a.height), (b.width, b.height), "sizes");
    let n = a.data.as_chunks::<4>().0.iter().zip(b.data.as_chunks::<4>().0).filter(|(p, q)| p.iter().zip(q.iter()).take(3).any(|(x, y)| x.abs_diff(*y) > 48)).count();
    n as f64 / (a.width * a.height) as f64
}

/// What a job's bytes must not hold (no object streams in a job, so keys are plain text).
fn assert_clean(path: &Path) {
    let b = std::fs::read(path).unwrap();
    for key in ["/Annots", "/AcroForm", "/JavaScript", "/OpenAction", "/Outlines", "/StructTreeRoot", "/EmbeddedFiles", "/Rotate", "/CropBox", "/ObjStm"] {
        assert!(!b.windows(key.len()).any(|w| w == key.as_bytes()), "{key} in the job");
    }
    if let Ok(o) = std::process::Command::new("qpdf").arg("--check").arg(path).output() {
        assert!(o.status.success(), "qpdf --check: {}", String::from_utf8_lossy(&o.stdout));
    }
}

/// A 300 x 400 page with a grey band of content and these annotations, each a filled 40 pt square
/// in its own colour (x from 20, every 50 pt):
/// red: Print; blue: no flags (screen only); green: NoView + Print (a print-only watermark);
/// black: Hidden + Print; yellow: a Highlight with Print (a markup); magenta: a Stamp with Print;
/// a Popup with Print; and a text field with a value and no appearance.
fn annotated() -> Vec<u8> {
    let sq = |c: &str| form("0 0 40 40", &format!("{c} rg 0 0 40 40 re f"));
    let objs: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [12 0 R] /DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 13 0 R >> >> >> /OpenAction << /S /JavaScript /JS (app.alert\\(1\\)) >> >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Contents 4 0 R /Annots [5 0 R 6 0 R 7 0 R 8 0 R 9 0 R 10 0 R 11 0 R 12 0 R] >>".into(),
        stream("0.5 g 0 0 300 20 re f"),
        "<< /Type /Annot /Subtype /Square /F 4 /Rect [20 300 60 340] /AP << /N 14 0 R >> >>".into(),
        "<< /Type /Annot /Subtype /Stamp /F 0 /Rect [70 300 110 340] /AP << /N 15 0 R >> >>".into(),
        "<< /Type /Annot /Subtype /Stamp /F 36 /Rect [120 300 160 340] /AP << /N 16 0 R >> >>".into(),
        "<< /Type /Annot /Subtype /Square /F 6 /Rect [170 300 210 340] /AP << /N 17 0 R >> >>".into(),
        "<< /Type /Annot /Subtype /Highlight /F 4 /Rect [20 200 60 240] /AP << /N 18 0 R >> >>".into(),
        "<< /Type /Annot /Subtype /Stamp /F 4 /Rect [70 200 110 240] /AP << /N 19 0 R >> >>".into(),
        "<< /Type /Annot /Subtype /Popup /F 4 /Open true /Rect [120 200 160 240] /AP << /N 14 0 R >> >>".into(),
        "<< /FT /Tx /T (name) /V (PRINTED) /F 4 /Type /Annot /Subtype /Widget /Rect [20 100 280 140] /P 3 0 R /DA (/Helv 24 Tf 0 0 0 rg) >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
        sq("1 0 0"),
        sq("0 0 1"),
        sq("0 1 0"),
        sq("0 0 0"),
        sq("1 1 0"),
        sq("1 0 1"),
    ];
    pdf(&objs.iter().map(String::as_str).collect::<Vec<_>>())
}

/// Page-space centre of the square at user-space x `x0`, y `y0` on the 400 pt tall page.
fn centre(x0: u32, y0: u32) -> (u32, u32) {
    (x0 + 20, 400 - (y0 + 20))
}

#[test]
fn annotations_print_by_their_flags_and_the_screen_is_unchanged() {
    let tmp = Tmp::new("print-annotations_print_by_their_flags_and_the_screen_is_unchanged");
    let src = annotated();
    let d = open(&src);
    let (out, r) = job(&tmp, &d, &PrintOptions::all(1), "flags.pdf");
    assert_clean(&out);
    // Printed: red, green (NoView), yellow (markup), magenta (stamp), the field. Left out:
    // blue (no Print flag), black (Hidden), the pop-up.
    assert_eq!((r.annotations, r.annotations_skipped, r.fields_drawn), (5, 3, 1), "{r:?}");
    let p = Document::open(&out).unwrap();
    let b = render(&p, 0, 1.0, false);
    let at = |x, y| {
        let (u, v) = centre(x, y);
        px(&b, u, v)
    };
    assert_eq!(at(20, 300), [255, 0, 0]);
    assert_eq!(at(70, 300), [255, 255, 255], "no Print flag: not printed");
    assert_eq!(at(120, 300), [0, 255, 0], "NoView + Print: printed");
    assert_eq!(at(170, 300), [255, 255, 255], "Hidden: not printed");
    assert_eq!(at(20, 200), [255, 255, 0]);
    assert_eq!(at(70, 200), [255, 0, 255]);
    assert_eq!(at(120, 200), [255, 255, 255], "pop-ups don't print");
    assert!(b.data.as_chunks::<4>().0.iter().skip((280 * 300) as usize).take(300 * 20).any(|p| p[0] < 80), "the field's value is drawn");
    assert_eq!(px(&b, 150, 390), [128, 128, 128], "the page's own content");

    // The screen keeps its own rules: the screen-only square shows, the print-only one doesn't.
    let s = Document::from_bytes(src.clone(), None).unwrap();
    let sb = render(&s, 0, 1.0, true);
    let (u, v) = centre(70, 300);
    assert_eq!(px(&sb, u, v), [0, 0, 255]);
    let (u, v) = centre(120, 300);
    assert_eq!(px(&sb, u, v), [255, 255, 255]);

    // Comments and markups off: the square and the highlight go; the stamps and the field stay.
    let (out, r) = job(&tmp, &d, &PrintOptions { markups: false, ..PrintOptions::all(1) }, "nomarkups.pdf");
    assert_eq!(r.annotations, 3);
    let b = render(&Document::open(&out).unwrap(), 0, 1.0, false);
    let (u, v) = centre(20, 200);
    assert_eq!(px(&b, u, v), [255, 255, 255]);
    let (u, v) = centre(70, 200);
    assert_eq!(px(&b, u, v), [255, 0, 255]);
    let (u, v) = centre(20, 300);
    assert_eq!(px(&b, u, v), [255, 255, 255], "a square is a markup");
    let (u, v) = centre(120, 300);
    assert_eq!(px(&b, u, v), [0, 255, 0], "a watermark stamp isn't");
}

/// A 400 x 300 media box cropped to [50 40 350 240] (300 x 200), turned 90°, with UserUnit 2:
/// shown 400 x 600 pt. Content: a red block in the crop's lower-left, a blue one outside it.
fn turned() -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /Rotate 90 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 300] /CropBox [50 40 350 240] /UserUnit 2 /Contents 4 0 R /Annots [5 0 R] >>".into(),
        stream("1 0 0 rg 50 40 60 30 re f 0 0 1 rg 0 0 40 30 re f 0 g 200 100 m 300 200 l S"),
        "<< /Type /Annot /Subtype /Square /F 4 /Rect [250 180 290 220] /AP << /N 6 0 R >> >>".into(),
        form("0 0 40 40", "0 1 0 rg 0 0 40 40 re f"),
    ];
    pdf(&objs.iter().map(String::as_str).collect::<Vec<_>>())
}

#[test]
fn the_crop_box_is_the_page_with_rotation_and_user_unit_baked_in() {
    let tmp = Tmp::new("print-the_crop_box_is_the_page_with_rotation_and_user_unit_baked_in");
    let src = turned();
    let (out, _) = job(&tmp, &open(&src), &PrintOptions::all(1), "turned.pdf");
    assert_clean(&out);
    let p = Document::open(&out).unwrap();
    let s = Document::from_bytes(src, None).unwrap();
    let size = p.page_size(0).unwrap();
    assert_eq!((size.w, size.h), (400.0, 600.0));
    // The reader shows the page's points without UserUnit; the job's points are the real size,
    // twice as large. At half the scale: the same picture.
    let a = render(&p, 0, 0.5, false);
    let b = render(&s, 0, 1.0, true);
    let s_size = s.page_size(0).unwrap();
    assert_eq!((s_size.w * 2.0, s_size.h * 2.0), (size.w, size.h));
    assert!(differ(&a, &b) < 0.01, "differ {}", differ(&a, &b));
    // Nothing outside the crop box (the blue block) is drawn.
    assert!(!a.data.as_chunks::<4>().0.iter().any(|p| p[2] > 200 && p[0] < 50 && p[1] < 50));
}

#[test]
fn pages_land_on_the_paper_turned_and_scaled_once() {
    let tmp = Tmp::new("print-pages_land_on_the_paper_turned_and_scaled_once");
    // A landscape page on Letter: turned, at its size; a page twice Letter's size: shrunk.
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 792 612] /Contents 4 0 R >>".into(),
        stream("1 0 0 rg 0 0 100 612 re f"),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1224 1584] /Contents 6 0 R >>".into(),
        stream("0 0 1 rg 0 0 1224 1584 re f"),
    ];
    let d = open(&pdf(&objs.iter().map(String::as_str).collect::<Vec<_>>()));
    let mut sheet = Sheet::new(612.0, 792.0);
    sheet.margins = [18.0; 4];
    let o = PrintOptions { pages: vec![1, 0], sheet: Some(sheet), ..PrintOptions::all(2) };
    let (out, r) = job(&tmp, &d, &o, "sheet.pdf");
    assert_eq!(r.pages, 2);
    assert_clean(&out);
    let p = Document::open(&out).unwrap();
    for i in 0..2 {
        let s = p.page_size(i).unwrap();
        assert_eq!((s.w, s.h), (612.0, 792.0), "every page is the paper");
    }
    // Page 2 first, shrunk to the printable area: it fits by width (576 / 1224), from 18 pt in.
    let b = render(&p, 0, 1.0, false);
    assert_eq!(px(&b, 19, 396), [0, 0, 255]);
    assert_eq!(px(&b, 17, 396), [255, 255, 255]);
    assert_eq!(px(&b, 306, 20), [255, 255, 255], "centred in height");
    // Page 1, turned counter-clockwise: its left edge (red) is now the paper's bottom.
    let b = render(&p, 1, 1.0, false);
    assert_eq!(px(&b, 306, 780), [255, 0, 0]);
    assert_eq!(px(&b, 306, 600), [255, 255, 255]);
    // Actual size centres a large page on the paper; Fit fills the printable area.
    let o = PrintOptions { pages: vec![1], sheet: Some(Sheet { scale: Scale::Fit, ..sheet }), ..PrintOptions::all(2) };
    let (out, _) = job(&tmp, &d, &o, "fit.pdf");
    let b = render(&Document::open(&out).unwrap(), 0, 1.0, false);
    assert_eq!(px(&b, 19, 396), [0, 0, 255]);
    let o = PrintOptions { pages: vec![1], sheet: Some(Sheet { scale: Scale::Actual, ..sheet }), ..PrintOptions::all(2) };
    let (out, _) = job(&tmp, &d, &o, "actual.pdf");
    let b = render(&Document::open(&out).unwrap(), 0, 1.0, false);
    assert!(b.data.as_chunks::<4>().0.iter().all(|p| p[..3] == [0, 0, 255]), "a page larger than the paper at its size covers it");
}

/// Two layers: "Screen" is on in the viewer but off for print (its usage applied by the Print
/// event), "Print" off in the viewer and on for print.
fn layered(as_event: bool) -> Vec<u8> {
    let objs = layered_objects(as_event);
    pdf(&objs.iter().map(String::as_str).collect::<Vec<_>>())
}

fn layered_objects(as_event: bool) -> Vec<String> {
    let as_ = if as_event { "/AS [<< /Event /Print /Category [/Print] /OCGs [5 0 R 6 0 R] >>]" } else { "" };
    vec![
        format!("<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [5 0 R 6 0 R] /D << /OFF [6 0 R] {as_} >> >> >>"),
        "<< /Type /Pages /Kids [3 0 R 7 0 R] /Count 2 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /Properties << /S 5 0 R /P 6 0 R >> >> /Contents 4 0 R >>".into(),
        stream("/OC /S BDC 1 0 0 rg 0 0 100 200 re f EMC /OC /P BDC 0 0 1 rg 100 0 100 200 re f EMC"),
        "<< /Type /OCG /Name (Screen) /Usage << /Print << /PrintState /OFF >> >> >>".into(),
        "<< /Type /OCG /Name (Print) /Usage << /Print << /PrintState /ON >> >> >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 8 0 R >>".into(),
        stream("0 1 0 rg 0 0 200 200 re f"),
    ]
}

#[test]
fn layers_print_in_their_print_state() {
    let tmp = Tmp::new("print-layers_print_in_their_print_state");
    let (out, r) = job(&tmp, &open(&layered(true)), &PrintOptions::all(2), "layers.pdf");
    assert_clean(&out);
    // The page with layers is an image (a reader that draws hidden layers can't get it wrong);
    // the other stays vector.
    assert_eq!(r.image_pages, 1, "{r:?}");
    let p = Document::open(&out).unwrap();
    let b = render(&p, 0, 1.0, false);
    assert_eq!(px(&b, 50, 100), [255, 255, 255], "the screen-only layer doesn't print");
    assert_eq!(px(&b, 150, 100), [0, 0, 255], "the print-only layer prints");
    let bytes = std::fs::read(&out).unwrap();
    assert!(bytes.windows(9).filter(|w| w == b"/DCTDecod").count() == 0);
    let b = render(&p, 1, 1.0, false);
    assert_eq!(px(&b, 100, 100), [0, 255, 0]);
    // Without the Print event the viewer's state is the print state.
    let (out, _) = job(&tmp, &open(&layered(false)), &PrintOptions::all(2), "layers2.pdf");
    let b = render(&Document::open(&out).unwrap(), 0, 1.0, false);
    assert_eq!(px(&b, 50, 100), [255, 0, 0]);
    assert_eq!(px(&b, 150, 100), [255, 255, 255]);
}

fn encrypted(print: bool, high: bool) -> Vec<u8> {
    let d = open(&turned());
    let e = EncryptOptions { user_password: String::new(), owner_password: "owner".into(), method: Method::Aes256, print, print_high_quality: high, modify: true, copy: true, annotate: true, fill_forms: true, accessibility: true, assemble: true, encrypt_metadata: true };
    d.to_bytes(&SaveOptions { encrypt: Some(e), ..Default::default() }).unwrap()
}

#[test]
fn the_print_permission_is_honoured() {
    let tmp = Tmp::new("print-the_print_permission_is_honoured");
    let no = open(&encrypted(false, false));
    assert_eq!(print::permission(&no), PrintPermission::Denied);
    assert!(print::print_document(&no, &PrintOptions::all(1), &tmp.path("denied.pdf")).is_err());
    let low = open(&encrypted(true, false));
    assert_eq!(print::permission(&low), PrintPermission::LowQuality);
    let (out, r) = job(&tmp, &low, &PrintOptions::all(1), "low.pdf");
    assert_eq!((r.image_pages, r.image_dpi), (1, Some(print::LOW_QUALITY_DPI)));
    assert_clean(&out);
    let full = open(&encrypted(true, true));
    assert_eq!(print::permission(&full), PrintPermission::Allowed);
    let (out, r) = job(&tmp, &full, &PrintOptions::all(1), "full.pdf");
    assert_eq!(r.image_pages, 0);
    assert!(!std::fs::read(&out).unwrap().windows(8).any(|w| w == b"/Encrypt"), "the job is decrypted");
}

/// When our renderer draws the job, a page with a layer hidden for printing stays vector and
/// looks as the image the other print paths get: layers and annotations in their print state.
#[test]
fn our_renderer_draws_layered_pages_as_the_image_shows_them() {
    // `layered`, with three annotations on its first page: one that prints, one with Print but
    // in the layer hidden for printing, one in the print-only layer.
    let annotated_layers = |as_event: bool| {
        let mut objs = layered_objects(as_event);
        objs[2] = objs[2].replace("/Contents 4 0 R", "/Contents 4 0 R /Annots [9 0 R 10 0 R 11 0 R]");
        objs.push("<< /Type /Annot /Subtype /Square /F 4 /Rect [10 150 40 180] /AP << /N 12 0 R >> >>".into());
        objs.push("<< /Type /Annot /Subtype /Square /F 4 /OC 5 0 R /Rect [60 150 90 180] /AP << /N 12 0 R >> >>".into());
        objs.push("<< /Type /Annot /Subtype /Square /F 4 /OC 6 0 R /Rect [110 150 140 180] /AP << /N 12 0 R >> >>".into());
        objs.push(form("0 0 30 30", "0 g 0 0 30 30 re f"));
        pdf(&objs.iter().map(String::as_str).collect::<Vec<_>>())
    };
    let tmp = Tmp::new("print-our_renderer_draws_layered_pages_as_the_image_shows_them");
    for as_event in [true, false] {
        let d = open(&annotated_layers(as_event));
        let (image, r) = job(&tmp, &d, &PrintOptions::all(2), &format!("layers-image-{as_event}.pdf"));
        assert_eq!(r.image_pages, 1, "{r:?}");
        let (vector, r) = job(&tmp, &d, &PrintOptions { drawn_by_us: true, ..PrintOptions::all(2) }, &format!("layers-vector-{as_event}.pdf"));
        assert_eq!((r.image_pages, r.image_dpi), (0, None), "{r:?}");
        assert_clean(&vector);
        let (image, vector) = (Document::open(&image).unwrap(), Document::open(&vector).unwrap());
        // At the image's own resolution the two are the same page but for the columns that
        // straddle the layers' edges (100 pt is 416.7 pixels): 3 columns of 833 rows, 0.36%.
        let scale = print::IMAGE_DPI / 72.0;
        let (a, b) = (render(&image, 0, scale, false), render(&vector, 0, scale, false));
        assert!(differ(&a, &b) < 0.005, "differ {}", differ(&a, &b));
        let b = render(&vector, 0, 1.0, false);
        let (shown, hidden) = if as_event { ([255, 255, 255], [0, 0, 255]) } else { ([255, 0, 0], [255, 255, 255]) };
        assert_eq!(px(&b, 50, 100), shown, "the screen-only layer, as_event {as_event}");
        assert_eq!(px(&b, 150, 100), hidden, "the print-only layer, as_event {as_event}");
        assert_eq!(px(&b, 25, 35), [0, 0, 0], "the annotation with Print prints");
        assert_eq!(px(&b, 75, 35), if as_event { [255, 255, 255] } else { [0, 0, 0] }, "the annotation in the layer off for print");
        assert_eq!(px(&b, 125, 35), if as_event { [0, 0, 0] } else { [255, 255, 255] }, "the annotation in the print-only layer");
        assert_eq!(render(&vector, 1, 1.0, false).data, render(&image, 1, 1.0, false).data, "the page without layers is the same job");
    }
}

#[test]
fn print_as_image_matches_the_vector_job() {
    let tmp = Tmp::new("print-print_as_image_matches_the_vector_job");
    let d = open(&annotated());
    let (vector, _) = job(&tmp, &d, &PrintOptions::all(1), "v.pdf");
    let (image, r) = job(&tmp, &d, &PrintOptions { as_image: Some(144.0), ..PrintOptions::all(1) }, "i.pdf");
    assert_eq!((r.image_pages, r.image_dpi), (1, Some(144.0)));
    assert_clean(&image);
    let a = render(&Document::open(&vector).unwrap(), 0, 2.0, false);
    let b = render(&Document::open(&image).unwrap(), 0, 2.0, false);
    assert!(differ(&a, &b) < 0.005, "differ {}", differ(&a, &b));
    // Only an image is left: no fonts, no forms.
    let bytes = std::fs::read(&image).unwrap();
    for key in ["/Font", "/Subtype /Form", "/Subtype/Form"] {
        assert!(!bytes.windows(key.len()).any(|w| w == key.as_bytes()), "{key}");
    }
    // A grey page is a grey image.
    let objs = ["<< /Type /Catalog /Pages 2 0 R >>".to_string(), "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(), "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R >>".into(), stream("0.3 g 10 10 50 50 re f")];
    let g = open(&pdf(&objs.iter().map(String::as_str).collect::<Vec<_>>()));
    let (gray, _) = job(&tmp, &g, &PrintOptions { as_image: Some(72.0), ..PrintOptions::all(1) }, "g.pdf");
    let bytes = std::fs::read(&gray).unwrap();
    assert!(bytes.windows(10).any(|w| w == b"DeviceGray"));
}

#[test]
fn edits_print_as_shown() {
    let tmp = Tmp::new("print-edits_print_as_shown");
    // Two pages swapped and the first turned, a markup added: the job is what the viewer shows.
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >>".into(),
        stream("1 0 0 rg 0 0 50 100 re f"),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 6 0 R >>".into(),
        stream("0 0 1 rg 0 0 300 50 re f"),
    ];
    let mut d = open(&pdf(&objs.iter().map(String::as_str).collect::<Vec<_>>()));
    let picks = vec![edit::Pick { source: 0, page: 1, rotate: 0 }, edit::Pick { source: 0, page: 0, rotate: 90 }];
    d.apply(Op::SetPages { picks, options: Default::default() }).unwrap();
    let m = edit::annots::Markup { shape: edit::annots::Shape::Square([20.0, 20.0, 80.0, 80.0]), color: [0.0, 0.6, 0.0], opacity: 1.0, width: 4.0, contents: None };
    let (id, date) = edit::annots::stamp();
    d.apply(Op::AddMarkup { page: 0, markup: m, id, date }).unwrap();
    let (out, r) = job(&tmp, &d, &PrintOptions::all(2), "edited.pdf");
    assert_eq!(r.annotations, 1);
    assert_clean(&out);
    let preview = Document::from_bytes(d.to_bytes(&SaveOptions::default()).unwrap(), None).unwrap();
    let p = Document::open(&out).unwrap();
    for i in 0..2 {
        let (a, b) = (render(&p, i, 1.0, false), render(&preview, i, 1.0, true));
        assert!(differ(&a, &b) < 0.002, "page {i} differs {}", differ(&a, &b));
    }
}

/// A long job gets a balanced page tree (a flat one makes CoreGraphics walk every page for each
/// page), its pages in order.
#[test]
fn long_jobs_get_a_balanced_page_tree() {
    let tmp = Tmp::new("print-long_jobs_get_a_balanced_page_tree");
    let n = 1500;
    let mut objs = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_string()];
    objs.push(format!("<< /Type /Pages /Kids [{}] /Count {n} >>", (0..n).map(|i| format!("{} 0 R", i + 4)).collect::<Vec<_>>().join(" ")));
    objs.push(stream("0 g 0 0 10 10 re f"));
    for i in 0..n {
        objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} 200] /Contents 3 0 R >>", 100 + i));
    }
    let d = open(&pdf(&objs.iter().map(String::as_str).collect::<Vec<_>>()));
    let pages: Vec<usize> = (0..n).rev().collect();
    let (out, r) = job(&tmp, &d, &PrintOptions { pages, ..PrintOptions::all(n) }, "long.pdf");
    assert_eq!(r.pages, n);
    assert_clean(&out);
    let p = Document::open(&out).unwrap();
    assert_eq!(p.page_count(), n);
    for i in [0, 1, 31, 32, 33, 700, n - 1] {
        assert_eq!(p.page_size(i).unwrap().w, (100 + n - 1 - i) as f32, "page {i} in order");
    }
    let j = edit::open(Arc::new(Bytes::open(&out).unwrap()), None, None).unwrap();
    let mut stack = vec![j.catalog().and_then(|c| c.get(b"Pages").and_then(|p| p.as_ref())).unwrap()];
    let mut depth = 0;
    while let Some(node) = stack.pop() {
        let nd = j.get_dict(node).unwrap();
        if nd.name(b"Type") == Some(b"Pages") {
            let kids = j.dget(&nd, b"Kids").and_then(|k| k.as_array().cloned()).unwrap();
            assert!(kids.len() <= 32, "{} kids in one node", kids.len());
            stack.extend(kids.iter().filter_map(|k| k.as_ref()));
            depth += 1;
        }
    }
    assert!(depth > 1);
}

/// A file prints as it is only when nothing in it needs the print rules applied.
#[test]
fn which_files_print_as_they_are() {
    let plain = ["<< /Type /Catalog /Pages 2 0 R >>".to_string(), "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(), "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Annots [5 0 R] >>".into(), stream("0 g 0 0 9 9 re f"), "<< /Type /Annot /Subtype /Link /F 4 /Rect [0 0 9 9] /A << /S /URI /URI (https://example.com) >> >>".into()];
    let plain = open(&pdf(&plain.iter().map(String::as_str).collect::<Vec<_>>()));
    assert_eq!(print::needs_rewrite(&plain), None, "links never print");
    assert_eq!(print::needs_rewrite(&open(&annotated())), Some("form fields"));
    assert_eq!(print::needs_rewrite(&open(&turned())), Some("cropped pages"));
    assert_eq!(print::needs_rewrite(&open(&layered(true))), Some("layers hidden for printing"));
    assert_eq!(print::needs_rewrite(&open(&encrypted(true, true))), Some("encrypted"));
    let mut edited = plain.clone();
    edited.apply(Op::Rotate { pages: vec![0], degrees: 90, absolute: false }).unwrap();
    assert_eq!(print::needs_rewrite(&edited), Some("edited"));
    // A stamp with the Print flag, and no form.
    let objs = ["<< /Type /Catalog /Pages 2 0 R >>".to_string(), "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(), "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [<< /Type /Annot /Subtype /Stamp /F 4 /Rect [0 0 9 9] /AP << /N 4 0 R >> >>] >>".into(), form("0 0 9 9", "0 g 0 0 9 9 re f")];
    assert_eq!(print::needs_rewrite(&open(&pdf(&objs.iter().map(String::as_str).collect::<Vec<_>>()))), Some("annotations that print"));
}

/// `pdf` with the trailer's `/ID [...]` taken out: the writer's second ID is fresh random bytes,
/// written as hex or, when they are mostly printable, as a literal string. The trailer comes after
/// every offset, so nothing else moves.
fn without_id(pdf: &[u8]) -> Vec<u8> {
    let at = pdf.windows(3).rposition(|w| w == b"/ID").expect("a trailer ID");
    let mut i = at + 3;
    let (mut depth, mut escaped) = (0usize, false);
    // To the array's `]`, skipping brackets inside literal strings (escapes and nested parentheses).
    loop {
        let c = pdf[i];
        i += 1;
        match c {
            _ if escaped => escaped = false,
            b'\\' if depth > 0 => escaped = true,
            b'(' => depth += 1,
            b')' if depth > 0 => depth -= 1,
            b']' if depth == 0 => break,
            _ => {}
        }
    }
    [&pdf[..at], &pdf[i..]].concat()
}

#[test]
fn the_trailer_id_is_taken_out_whatever_its_form() {
    let hex = b"<</Root 1 0 R/ID[<4BDD> <0AD8>]/Size 13>>\nstartxref\n1479";
    let lit = b"<</Root 1 0 R/ID[<4BDD> (a\\)]b(c)\\\\)]/Size 13>>\nstartxref\n1479";
    assert_eq!(without_id(hex), b"<</Root 1 0 R/Size 13>>\nstartxref\n1479");
    assert_eq!(without_id(hex), without_id(lit));
}

/// The job streamed into a sink is the job written to a file, byte for byte but for the
/// writer's fresh document ID.
#[test]
fn a_job_streams_into_a_pipe() {
    let tmp = Tmp::new("print-a_job_streams_into_a_pipe");
    let d = open(&annotated());
    let (file, _) = job(&tmp, &d, &PrintOptions::all(1), "piped-file.pdf");
    let mut sink = Vec::new();
    let r = print::print_to(&d, &PrintOptions::all(1), &mut sink).unwrap();
    assert_eq!(r.bytes as usize, sink.len());
    // Not just the length: a mostly printable random ID is written as a literal string, whose
    // length differs from the usual hex (about one write in 300).
    assert!(without_id(&sink) == without_id(&std::fs::read(&file).unwrap()), "the streamed job differs from the file");
    let mut img = Vec::new();
    print::print_to(&d, &PrintOptions { as_image: Some(72.0), ..PrintOptions::all(1) }, &mut img).unwrap();
    assert!(Document::from_bytes(img, None).unwrap().page_count() == 1);
}

/// Corpus files, when they are there (`scripts/fetch-corpus.sh`): the filled IRS forms and the
/// rest print with the same pixels the reader shows (every annotation in them prints), and pass
/// `qpdf --check`.
#[test]
fn corpus_jobs_look_like_the_screen() {
    let tmp = Tmp::new("print-corpus_jobs_look_like_the_screen");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let files = ["f1040.pdf", "form_irs_fw4.pdf", "form_irs_f1040.pdf", "attention.pdf", "udhr_chn.pdf", "scan_harryallen.pdf", "bench/heavy_transparency.pdf"];
    for f in files {
        let path = root.join(f);
        let Ok(bytes) = Bytes::open(&path) else { continue };
        let mut d = edit::open(Arc::new(bytes), None, Some(&path)).unwrap();
        // Fill every text field so the values have to print.
        let fs = edit::forms::fields(&d);
        let values: Vec<_> = fs.iter().filter(|f| matches!(f.kind, edit::forms::Kind::Text { comb: false, .. }) && !f.read_only).take(40).map(|f| (f.field, edit::forms::Value::Text("Printed 123".into()))).collect();
        if !values.is_empty() {
            d.apply(Op::SetFields { values }).unwrap();
        }
        let n = d.page_count().min(3);
        let (out, _) = job(&tmp, &d, &PrintOptions { pages: (0..n).collect(), ..PrintOptions::all(n) }, &format!("corpus-{}.pdf", f.replace('/', "-")));
        assert_clean(&out);
        let shown = Document::from_bytes(d.to_bytes(&SaveOptions::default()).unwrap(), None).unwrap();
        let p = Document::open(&out).unwrap();
        for i in 0..n {
            let (a, b) = (render(&p, i, 1.0, false), render(&shown, i, 1.0, true));
            let x = differ(&a, &b);
            assert!(x < 0.003, "{f} page {} differs {x}", i + 1);
        }
    }
}

/// `READER_PRINT_FIXTURES=DIR`: write the files the platform checks print through the app
/// (scripts/print-check-macos.sh): the annotation cases, the turned and cropped page, layers, and
/// the IRS forms filled.
#[test]
fn write_fixtures_for_platform_checks() {
    let Some(dir) = std::env::var_os("READER_PRINT_FIXTURES").map(PathBuf::from) else { return };
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("annotations.pdf"), annotated()).unwrap();
    std::fs::write(dir.join("turned.pdf"), turned()).unwrap();
    std::fs::write(dir.join("layers.pdf"), layered(true)).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    for f in ["form_irs_fw4.pdf", "form_irs_f1040.pdf", "f1040.pdf"] {
        let path = root.join(f);
        let Ok(bytes) = Bytes::open(&path) else { continue };
        let mut d = edit::open(Arc::new(bytes), None, Some(&path)).unwrap();
        let fs = edit::forms::fields(&d);
        let mut values = Vec::new();
        for (i, f) in fs.iter().filter(|f| !f.read_only).enumerate() {
            let v = match &f.kind {
                edit::forms::Kind::Text { comb: false, .. } => edit::forms::Value::Text(format!("Filled {}", i + 1)),
                edit::forms::Kind::Check if i % 2 == 0 => edit::forms::Value::On(f.widgets.iter().find_map(|w| w.on.clone())),
                _ => continue,
            };
            values.push((f.field, v));
        }
        d.apply(Op::SetFields { values }).unwrap();
        let out = dir.join(f.replace(".pdf", "_filled.pdf"));
        d.save(&out, false, &SaveOptions { new_file: true, mode: edit::SaveMode::Incremental, ..Default::default() }).unwrap();
    }
}
