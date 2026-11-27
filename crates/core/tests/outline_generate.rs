//! Generating an outline: from a tagged document's headings (through its role map), and from
//! the text of an untagged one (sizes and numbering, running heads left out).

use reader_core::outline::{GenerateFrom, OutlineSource};
use reader_core::{CancelToken, Document, OutlineItem};

/// A PDF of these page contents (Helvetica as /F1) and extra objects after the pages; the
/// catalog takes `catalog_extra`.
fn pdf(pages: &[String], extra: &[String], catalog_extra: &str) -> Vec<u8> {
    pdf_with(pages, &[], extra, catalog_extra)
}

/// [`pdf`] with each page's `/Annots` array (in order; pages past the list have none).
fn pdf_with(pages: &[String], annots: &[String], extra: &[String], catalog_extra: &str) -> Vec<u8> {
    let n = pages.len();
    // 1 catalog, 2 pages, 3 font, then (page, content) pairs, then extras.
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + 2 * i)).collect();
    let mut objs = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {catalog_extra} >>"),
        format!("<< /Type /Pages /Kids [{}] /Count {n} /MediaBox [0 0 612 792] >>", kids.join(" ")),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    for (i, c) in pages.iter().enumerate() {
        let a = annots.get(i).map(|a| format!("/Annots [{a}]")).unwrap_or_default();
        objs.push(format!("<< /Type /Page /Parent 2 0 R /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> /StructParents {i} {a} >>", 5 + 2 * i));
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
    let g = doc.generate_outline(reader_core::outline::GenerateFrom::Auto, &CancelToken::new()).unwrap();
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
    let g = doc.generate_outline(reader_core::outline::GenerateFrom::Auto, &CancelToken::new()).unwrap();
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
/// A link annotation over `[x0, y0, x1, y1]` (user space) to the top of page `page` (0-based).
fn link(r: [f32; 4], page: usize) -> String {
    format!("<< /Type /Annot /Subtype /Link /Rect [{} {} {} {}] /Border [0 0 0] /Dest [{} 0 R /XYZ 0 760 0] >>", r[0], r[1], r[2], r[3], 4 + 2 * page)
}

fn body(title: &str) -> String {
    let mut c = line(16.0, 740.0, title);
    for k in 0..20 {
        c += &line(10.0, 700.0 - 14.0 * k as f32, "Body text set in the usual size for reading, line after line.");
    }
    c
}

#[test]
fn a_contents_page_with_links_gives_its_entries() {
    // Numbered entries, each line a link, with leaders and page numbers.
    let entries = [("1 Introduction", 2), ("1.1 Scope", 2), ("1.2 Terms", 3), ("2 Syntax", 4), ("2.1 Objects", 4), ("3 Graphics", 5)];
    let mut toc = line(18.0, 740.0, "Contents");
    let mut annots = Vec::new();
    for (k, (t, p)) in entries.iter().enumerate() {
        let y = 700.0 - 20.0 * k as f32;
        toc += &line(11.0, y, &format!("{t} . . . . . . . . . . . . {}", p + 1));
        annots.push(link([72.0, y - 3.0, 540.0, y + 10.0], *p));
    }
    let mut pages = vec![line(20.0, 600.0, "A Title Page"), toc];
    pages.extend((2..6).map(|p| body(&format!("Page {}", p + 1))));
    let doc = Document::from_bytes(pdf_with(&pages, &[String::new(), annots.join(" ")], &[], ""), None).unwrap();
    let g = doc.generate_outline(GenerateFrom::Auto, &CancelToken::new()).unwrap();
    // Six entries are too few to stand for the contents on their own (auto wants eight)...
    assert_eq!(g.source, OutlineSource::Text);
    // ...but asked for, they're the outline.
    let g = doc.generate_outline(GenerateFrom::Toc, &CancelToken::new()).unwrap();
    assert_eq!(g.source, OutlineSource::Toc);
    assert_eq!(
        tree(&g.items),
        [
            (0, "1 Introduction".into(), Some(2)),
            (1, "1.1 Scope".into(), Some(2)),
            (1, "1.2 Terms".into(), Some(3)),
            (0, "2 Syntax".into(), Some(4)),
            (1, "2.1 Objects".into(), Some(4)),
            (0, "3 Graphics".into(), Some(5)),
        ]
    );
}

#[test]
fn indents_give_levels_and_a_number_link_takes_its_line() {
    // Unnumbered, indented entries over two contents pages; only the page numbers are links.
    let entries = [(0, "Getting Started", 3), (1, "About Version Control", 3), (1, "A Short History", 4), (0, "Git Basics", 5), (1, "Getting a Repository", 5), (2, "Cloning", 6), (0, "Branching", 7), (1, "Branches in a Nutshell", 7), (1, "Rebasing", 8), (0, "Index", 9)];
    let mut tocs = [line(18.0, 740.0, "Table of Contents"), String::new()];
    let mut annots = [Vec::new(), Vec::new()];
    for (k, (lvl, t, p)) in entries.iter().enumerate() {
        let (pg, row) = (k / 5, k % 5);
        let y = 700.0 - 20.0 * row as f32;
        tocs[pg] += &format!("BT /F1 11 Tf {} {y} Td ({t}) Tj ET\nBT /F1 11 Tf 520 {y} Td ({}) Tj ET\n", 72.0 + 18.0 * *lvl as f32, p + 1);
        annots[pg].push(link([518.0, y - 3.0, 540.0, y + 10.0], *p));
    }
    let mut pages = vec![line(20.0, 600.0, "A Title Page"), tocs[0].clone(), tocs[1].clone()];
    pages.extend((3..10).map(|p| body(&format!("Chapter page {}", p + 1))));
    let doc = Document::from_bytes(pdf_with(&pages, &[String::new(), annots[0].join(" "), annots[1].join(" ")], &[], ""), None).unwrap();
    let g = doc.generate_outline(GenerateFrom::Auto, &CancelToken::new()).unwrap();
    assert_eq!(g.source, OutlineSource::Toc, "ten entries to eight pages: clearly the contents");
    let want: Vec<(usize, String, Option<usize>)> = entries.iter().map(|(l, t, p)| (*l, t.to_string(), Some(*p))).collect();
    assert_eq!(tree(&g.items), want);
}