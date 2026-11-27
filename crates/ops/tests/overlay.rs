//! Previews of edits: the overlay a reader shows over the original file matches the saved file.

use reader_core::{CancelToken, Document, RenderRequest};
use reader_ops::Bytes;
use reader_ops::edit::{self, EditDoc, Op, Pick, SaveOptions};
use std::sync::Arc;

/// Pages of different sizes, each with a different mark, sizes and resources inherited.
fn doc(marks: &[(f64, f64)]) -> Vec<u8> {
    let n = marks.len();
    let mut objs: Vec<String> = vec!["<< /Type /Catalog /Pages 2 0 R >>".into()];
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 3 + 2 * i)).collect();
    objs.push(format!("<< /Type /Pages /Kids [{}] /Count {n} /MediaBox [0 0 200 300] /Resources << >> >>", kids.join(" ")));
    for (i, (x, y)) in marks.iter().enumerate() {
        let media = if i % 2 == 1 { " /MediaBox [0 0 300 200]" } else { "" };
        objs.push(format!("<< /Type /Page /Parent 2 0 R /Contents {} 0 R{media} >>", 4 + 2 * i));
        let s = format!("0 0 1 rg {x} {y} 40 30 re f");
        objs.push(format!("<< /Length {} >>\nstream\n{s}\nendstream", s.len()));
    }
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

fn open(b: &[u8]) -> EditDoc {
    edit::open(Arc::new(Bytes::Owned(b.to_vec())), None, None).unwrap()
}

/// Every page's size and pixels at a small scale.
fn look(d: &Document) -> Vec<(u32, u32, Vec<u8>)> {
    (0..d.page_count())
        .map(|p| {
            let b = d.render(&RenderRequest::page(p, 0.25), &CancelToken::new()).unwrap();
            (b.width, b.height, b.data)
        })
        .collect()
}

/// The preview over the original shows what the saved file shows.
fn same(base: &[u8], e: &EditDoc) {
    let original = Document::from_bytes(base.to_vec(), None).unwrap();
    let preview = original.with_overlay(e.overlay().unwrap()).unwrap();
    let saved = Document::from_bytes(e.to_bytes(&SaveOptions::default()).unwrap(), None).unwrap();
    assert_eq!(preview.page_count(), saved.page_count());
    assert_eq!(preview.page_sizes(), saved.page_sizes());
    assert!(look(&preview) == look(&saved), "the preview's pixels differ from the saved file's");
}

#[test]
fn rotate_and_page_lists() {
    let base = doc(&[(10.0, 10.0), (60.0, 20.0), (100.0, 150.0)]);
    let mut e = open(&base);
    same(&base, &e);
    e.apply(Op::Rotate { pages: vec![1], degrees: 90, absolute: false }).unwrap();
    same(&base, &e);
    // Reorder, duplicate (turned), delete.
    let p = |page, rotate| Pick { source: 0, page, rotate };
    e.apply(Op::SetPages { picks: vec![p(2, 0), p(0, 0), p(0, 180), p(1, 0)], options: Default::default() }).unwrap();
    same(&base, &e);
    e.apply(Op::Rotate { pages: vec![0, 3], degrees: -90, absolute: false }).unwrap();
    same(&base, &e);
    let keys = e.page_keys();
    e.undo().unwrap();
    same(&base, &e);
    let after = e.page_keys();
    // Only the turned pages changed.
    assert_eq!(keys.iter().zip(&after).map(|(a, b)| a != b).collect::<Vec<_>>(), [true, false, false, true]);
}

#[test]
fn pages_from_another_document() {
    let base = doc(&[(10.0, 10.0), (60.0, 20.0)]);
    let other = doc(&[(150.0, 250.0), (20.0, 80.0), (5.0, 5.0)]);
    let mut e = open(&base);
    let s = e.add_source(Arc::new(edit::source(Arc::new(Bytes::Owned(other.clone())), None, None, 1).unwrap()));
    let picks = vec![Pick { source: 0, page: 0, rotate: 0 }, Pick { source: s, page: 2, rotate: 0 }, Pick { source: s, page: 0, rotate: 90 }, Pick { source: 0, page: 1, rotate: 0 }];
    e.apply(Op::SetPages { picks, options: Default::default() }).unwrap();
    same(&base, &e);
    // Only the inserted pages' objects are copied, not the other document's tree or pages.
    let o = e.overlay().unwrap();
    assert_eq!(o.data.windows(9).filter(|w| w == b"/Type/Page" || w == b"/Type /Pa").count(), 0);
    assert!(o.objects.len() <= 2 /* catalog, tree */ + 4 /* pages */ + 2 /* inserted contents */, "{} objects", o.objects.len());
}

#[test]
fn a_real_file() {
    let Ok(path) = std::env::var("READER_CORPUS").map(|c| std::path::Path::new(&c).join("progit.pdf")) else { return };
    let Ok(base) = std::fs::read(&path) else { return };
    let original = Document::from_bytes(base.clone(), None).unwrap();
    let mut e = open(&base);
    e.apply(Op::Rotate { pages: vec![3], degrees: 90, absolute: false }).unwrap();
    let mut picks = e.picks();
    picks.swap(0, 5);
    picks.remove(10);
    e.apply(Op::SetPages { picks, options: Default::default() }).unwrap();
    let t0 = std::time::Instant::now();
    let o = e.overlay().unwrap();
    let t1 = t0.elapsed();
    let preview = original.with_overlay(o).unwrap();
    let sizes = preview.page_sizes();
    eprintln!("{} pages: overlay {:.1} ms, preview with sizes {:.1} ms", sizes.len(), t1.as_secs_f64() * 1e3, t0.elapsed().as_secs_f64() * 1e3);
    assert_eq!(preview.page_count(), original.page_count() - 1);
    let saved = Document::from_bytes(e.to_bytes(&SaveOptions::default()).unwrap(), None).unwrap();
    for p in [0, 3, 5, 9, 10, 400] {
        let r = |d: &Document| d.render(&RenderRequest::page(p, 0.25), &CancelToken::new()).unwrap().data;
        let (a, b) = (r(&preview), r(&saved));
        let diff = a.iter().zip(&b).filter(|(x, y)| x != y).count();
        if diff > 0 && std::env::var_os("DUMP").is_some() {
            let w = preview.render(&RenderRequest::page(p, 0.25), &CancelToken::new()).unwrap().width;
            for (n, px) in [("preview", &a), ("saved", &b)] {
                let f = std::fs::File::create(format!("/tmp/{n}-{p}.png")).unwrap();
                let mut enc = png::Encoder::new(f, w, (px.len() / 4) as u32 / w);
                enc.set_color(png::ColorType::Rgba);
                enc.write_header().unwrap().write_image_data(px).unwrap();
            }
        }
        assert!(a.len() == b.len() && diff == 0, "page {p}: {} vs {} bytes, {diff} differ", a.len(), b.len());
    }
}
