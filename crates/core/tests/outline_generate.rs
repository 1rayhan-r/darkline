//! Generating an outline: from a tagged document's headings (through its role map), and from
//! the text of an untagged one (sizes and numbering, running heads left out).

use reader_core::outline::OutlineSource;
use reader_core::{CancelToken, Document, OutlineItem};

/// A PDF of these page contents (Helvetica as /F1) and extra objects after the pages; the
/// catalog takes \`catalog_extra\`.
fn pdf(pages: &[String], extra: &[String], catalog_extra: &str) -> Vec<u8> {
    let n = pages.len();
    // 1 catalog, 2 pages, 3 font, then (page, content) pairs, then extras.
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + 2 * i)).collect();
    let mut objs = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {catalog_extra} >>"),
        format!("<< /Type /Pages /Kids [{}] /Count {n} /MediaBox [0 0 612 792] >>", kids.join(" ")),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    for (i, c) in pages.iter().enumerate() {
        objs.push(format!("<< /Type /Page /Parent 2 0 R /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> /StructParents {i} >>", 5 + 2 * i));
        objs.push(format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len() + 1));
    }
    objs.extend(extra.iter().cloned());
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

fn line(size: f32, y: f32, text: &str) -> String {
    format!("BT /F1 {size} Tf 72 {y} Td ({text}) Tj ET\n")
}

fn tree(items: &[OutlineItem]) -> Vec<(usize, String, Option<usize>)> {
    let mut v = Vec::new();
    OutlineItem::walk(items, &mut v, 0);
    v.into_iter().map(|(d, i)| (d, i.title.clone(), i.page)).collect()
}

#[test]
fn a_tagged_document_gives_its_headings() {
    let body = |mcid: i32, y: f32| format!("/P << /MCID {mcid} >> BDC {}EMC\n", line(10.0, y, "Body text set in the usual size for reading."));
    let p1 = format!("/Title << /MCID 0 >> BDC {}EMC\n{}/H2 << /MCID 2 >> BDC {}EMC\n{}", line(12.0, 700.0, "Getting started"), body(1, 680.0), line(12.0, 640.0, "Installing"), body(3, 620.0));
    let p2 = format!("/Title << /MCID 0 >> BDC {}EMC\n{}", line(12.0, 700.0, "Using it"), body(1, 680.0));
    // Pages are objects 4 and 6; the structure elements follow the contents (8, 9, ...).
    let extra = [
        "<< /Type /StructTreeRoot /K 9 0 R /RoleMap << /Title /H1 >> >>".to_string(),
        "<< /Type /StructElem /S /Document /K [10 0 R 11 0 R 12 0 R 13 0 R 14 0 R] >>".into(),
        "<< /Type /StructElem /S /Title /Pg 4 0 R /K 0 >>".into(),
        "<< /Type /StructElem /S /P /Pg 4 0 R /K 1 >>".into(),
        "<< /Type /StructElem /S /H2 /Pg 4 0 R /K [2] >>".into(),
        "<< /Type /StructElem /S /P /Pg 4 0 R /K 3 >>".into(),
        "<< /Type /StructElem /S /Title /K << /Type /MCR /Pg 6 0 R /MCID 0 >> >>".into(),
    ];
    let doc = Document::from_bytes(pdf(&[p1, p2], &extra, "/StructTreeRoot 8 0 R /MarkInfo << /Marked true >>"), None).unwrap();
    let g = doc.generate_outline(&CancelToken::new()).unwrap();
    assert_eq!(g.source, OutlineSource::Tagged);
    assert_eq!(tree(&g.items), [(0, "Getting started".into(), Some(0)), (1, "Installing".into(), Some(0)), (0, "Using it".into(), Some(1))]);
    // The heading's top, a little above its letters.
    let top = g.items[0].top.unwrap();
    assert!((75.0..92.0).contains(&top), "{top}");
}

#[test]
fn an_untagged_document_gives_its_larger_and_numbered_lines() {
    let mut pages = Vec::new();
    let heads = [
        vec![(18.0, "1 Introduction"), (13.0, "1.1 Why it matters"), (13.0, "1.2 What follows")],
        vec![(13.0, "1.3 A last word")],
        vec![(18.0, "2 Methods"), (13.0, "2.1 Data")],
    ];
    for (i, hs) in heads.iter().enumerate() {
        let mut c = line(9.0, 760.0, "A Book About Things");
        let mut y = 720.0;
        for (size, h) in hs {
            c += &line(*size, y, h);
            y -= 2.0 * size;
            for _ in 0..8 {
                c += &line(10.0, y, "Body text set in the usual size for reading, line after line.");
                y -= 13.0;
            }
            y -= 10.0;
        }
        c += &line(9.0, 30.0, &format!("Page {}", i + 1));
        pages.push(c);
    }
    let doc = Document::from_bytes(pdf(&pages, &[], ""), None).unwrap();
    // A bookmark's title: the heading in view, past the running head.
    assert_eq!(reader_core::outline::heading_near(&doc, 2, 0.0, 400.0).as_deref(), Some("2 Methods"));
    assert_eq!(reader_core::outline::heading_near(&doc, 2, 100.0, 400.0).as_deref(), Some("2.1 Data"));
    assert_eq!(reader_core::outline::heading_near(&doc, 1, 300.0, 100.0), None);
    let g = doc.generate_outline(&CancelToken::new()).unwrap();
    assert_eq!(g.source, OutlineSource::Text);
    assert_eq!(
        tree(&g.items),
        [
            (0, "1 Introduction".into(), Some(0)),
            (1, "1.1 Why it matters".into(), Some(0)),
            (1, "1.2 What follows".into(), Some(0)),
            (1, "1.3 A last word".into(), Some(1)),
            (0, "2 Methods".into(), Some(2)),
            (1, "2.1 Data".into(), Some(2)),
        ]
    );
}
