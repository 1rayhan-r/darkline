use reader_ops::Bytes;
use reader_ops::pdf::Source;
use std::sync::Arc;
use std::time::Instant;
fn main() {
    let p = std::env::args().nth(1).unwrap();
    for _ in 0..3 {
        let t = Instant::now();
        let b = Arc::new(Bytes::open(&p).unwrap());
        let s = Source::open(b.clone(), None, 0).unwrap();
        let t1 = t.elapsed();
        let n = s.page_refs().len();
        let t = Instant::now();
        let r = Source::check(b.clone(), None, Some(n));
        let t2 = t.elapsed();
        let t = Instant::now();
        let data: hayro_interpret::hayro_syntax::PdfData = b.clone().into();
        let pdf = hayro_interpret::hayro_syntax::Pdf::new(data).ok().unwrap();
        let t3 = t.elapsed();
        let t = Instant::now();
        let np = pdf.pages().len();
        let t4 = t.elapsed();
        println!("open {t1:?}  check {t2:?} {r:?}  Pdf::new {t3:?}  pages() {t4:?} ({np}, sections {})", s.sections().len());
    }
}
