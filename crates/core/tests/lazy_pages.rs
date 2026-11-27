//! The page tree is read lazily (vendored hayro-syntax): pages found through the kids' counts
//! must be the pages the full walk finds, and trees whose counts lie must still open.

use reader_core::{Document, Size};
use std::path::Path;

/// A PDF whose page tree has `leaves` pages under nodes as `tree` describes. Each page's
/// MediaBox width is 100 + its index, so pages can be told apart by size.
enum Node {
    Pages { count: Option<i64>, kids: Vec<Node> },
    Page,
}

fn build(root: Node) -> Vec<u8> {
    let mut objs: Vec<String> = vec![String::new(), String::new()]; // 1: catalog, 2: root
    let mut page_no = 0;
    fn emit(n: &Node, parent: usize, id: usize, objs: &mut Vec<String>, page_no: &mut usize) {
        match n {
            Node::Page => {
                objs[id - 1] = format!("<< /Type /Page /Parent {parent} 0 R /MediaBox [0 0 {} 500] >>", 100 + *page_no);
                *page_no += 1;
            }
            Node::Pages { count, kids } => {
                let ids: Vec<usize> = kids
                    .iter()
                    .map(|_| {
                        objs.push(String::new());
                        objs.len()
                    })
                    .collect();
                for (k, kid_id) in kids.iter().zip(&ids) {
                    emit(k, id, *kid_id, objs, page_no);
                }
                let refs: Vec<String> = ids.iter().map(|i| format!("{i} 0 R")).collect();
                let count = count.map(|c| format!("/Count {c} ")).unwrap_or_default();
                objs[id - 1] = format!("<< /Type /Pages {count}/Kids [{}] >>", refs.join(" "));
            }
        }
    }
    objs[0] = "<< /Type /Catalog /Pages 2 0 R >>".into();
    emit(&root, 0, 2, &mut objs, &mut page_no);
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let x = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
    for o in offs {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).bytes());
    out
}

fn pages(n: usize) -> Vec<Node> {
    (0..n).map(|_| Node::Page).collect()
}

fn node(count: Option<i64>, kids: Vec<Node>) -> Node {
    Node::Pages { count, kids }
}

/// Widths found by looking pages up one by one (lazily, back to front), and by the walk.
fn widths(bytes: &[u8]) -> (Vec<f32>, Vec<f32>) {
    let lazy = Document::from_bytes(bytes.to_vec(), None).unwrap();
    let mut a: Vec<f32> = (0..lazy.page_count()).rev().map(|i| lazy.page_size(i).unwrap().w).collect();
    a.reverse();
    let walked = Document::from_bytes(bytes.to_vec(), None).unwrap();
    let b = walked.page_sizes().iter().map(|s| s.w).collect();
    (a, b)
}

fn expect(n: usize) -> Vec<f32> {
    (0..n).map(|i| 100.0 + i as f32).collect()
}

#[test]
fn balanced_tree() {
    let t = node(Some(9), vec![node(Some(3), pages(3)), node(Some(2), pages(2)), node(Some(4), vec![node(Some(1), pages(1)), Node::Page, node(Some(2), pages(2))])]);
    let (a, b) = widths(&build(t));
    assert_eq!(a, expect(9));
    assert_eq!(b, expect(9));
}

#[test]
fn flat_tree() {
    let (a, b) = widths(&build(node(Some(500), pages(500))));
    assert_eq!(a, expect(500));
    assert_eq!(b, expect(500));
}

#[test]
fn root_count_too_high_walks() {
    let (a, b) = widths(&build(node(Some(12), vec![node(Some(3), pages(3)), node(Some(4), pages(4))])));
    assert_eq!(a, expect(7));
    assert_eq!(b, expect(7));
}

#[test]
fn missing_count_walks() {
    let (a, b) = widths(&build(node(None, vec![node(Some(3), pages(3)), node(None, pages(2))])));
    assert_eq!(a, expect(5));
    assert_eq!(b, expect(5));
}

#[test]
fn inner_count_lies() {
    // The root adds up, but a node claims 3 pages and holds 2: lookups in it fall back to the walk.
    let t = node(Some(6), vec![node(Some(3), pages(2)), node(Some(3), pages(3))]);
    let doc = Document::from_bytes(build(t), None).unwrap();
    assert_eq!(doc.page_count(), 6);
    // The walk finds 5 pages; the sixth promised page fails instead of showing another's.
    let w: Vec<Option<f32>> = (0..6).map(|i| doc.page_size(i).ok().map(|s: Size| s.w)).collect();
    assert_eq!(&w[..5], &expect(5).into_iter().map(Some).collect::<Vec<_>>()[..]);
    assert_eq!(w[5], None);
}

#[test]
fn corpus_lazy_matches_walk() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let files = ["attention.pdf", "progit.pdf", "pdf_reference_1-7.pdf", "pdf32000_2008.pdf", "bench/book_postgresql17_A4.pdf", "synthetic/p10k_broken.pdf"];
    for f in files {
        let path = root.join(f);
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let (a, b) = widths(&bytes);
        assert_eq!(a, b, "{f}");
    }
}
