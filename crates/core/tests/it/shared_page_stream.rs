//! A page's decoded content stream is shared by its detached copies while one holds it
//! (vendored hayro-syntax): each rendering thread used to decode and keep its own (a map's
//! 21 MB, five times at launch).

use hayro_interpret::hayro_syntax::Pdf;

/// One page whose content is an array of two streams.
fn two_streams() -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] /Contents [4 0 R 5 0 R] >>",
        "<< /Length 5 >>\nstream\n0 0 m\nendstream",
        "<< /Length 7 >>\nstream\n1 1 l S\nendstream",
    ];
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for o in offsets {
        pdf.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
    pdf
}

#[test]
fn detached_copies_share_the_decoded_stream_while_one_holds_it() {
    let pdf = Pdf::new(two_streams()).unwrap();
    let page = pdf.pages().get(0).unwrap();
    let (a, b) = (page.detached(), page.detached());
    let (sa, sb) = (a.page_stream().unwrap(), b.page_stream().unwrap());
    assert_eq!(sa, b"0 0 m 1 1 l S ");
    assert!(std::ptr::eq(sa, sb), "copies alive together decode once");
    // Nothing keeps it once they're gone: a later copy decodes it again.
    drop((a, b));
    assert_eq!(page.detached().page_stream().unwrap(), b"0 0 m 1 1 l S ");
}
