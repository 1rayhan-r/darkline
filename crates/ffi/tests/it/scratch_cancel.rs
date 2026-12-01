//! Scratch (not committed): reader_export cancelled near its end on the PDF Reference.
use reader::*;
use std::ffi::CString;
use std::os::fd::AsRawFd;
use std::ptr;
use std::time::{Duration, Instant};

struct P(*mut ReaderDocument, *mut ReaderCancel);
unsafe impl Send for P {}

unsafe fn run(p: &CString, fmt: u32, cancel_ms: Option<u64>) -> (ReaderStatus, u128, bool) {
    unsafe {
        let mut d = ptr::null_mut();
        assert_eq!(reader_open_path(p.as_ptr(), ptr::null(), 0, &mut d), ReaderStatus::Ok);
        let c = reader_cancel_new();
        let out = std::env::temp_dir().join(format!("cancel-probe-{fmt}"));
        let _ = std::fs::remove_file(&out);
        let f = std::fs::File::create_new(&out).unwrap();
        let fd = f.as_raw_fd();
        let pp = P(d, c);
        let start = Instant::now();
        let h = std::thread::spawn(move || {
            let pp = pp;
            (reader_export(pp.0, fmt, fd, pp.1, ptr::null_mut()), Instant::now())
        });
        let mut at = None;
        if let Some(ms) = cancel_ms {
            std::thread::sleep(Duration::from_millis(ms));
            at = Some(Instant::now());
            reader_cancel_cancel(c);
        }
        let (st, done) = h.join().unwrap();
        drop(f);
        reader_cancel_free(c);
        reader_close(d);
        ((st), (done - start).as_millis(), at.is_some_and(|a| a < done))
    }
}

#[test]
fn scratch_cancel_probe() {
    let src = std::path::Path::new(env!("HOME")).join("workspace/ossuary-corpus/pdf_reference_1-7.pdf");
    let p = CString::new(src.to_str().unwrap()).unwrap();
    for (name, fmt) in [("docx", READER_EXPORT_DOCX), ("xlsx", READER_EXPORT_XLSX), ("md", READER_EXPORT_MARKDOWN)] {
        let (_, total, _) = unsafe { run(&p, fmt, None) };
        for frac in [0.80, 0.88, 0.94, 0.98] {
            let ms = (total as f64 * frac) as u64;
            let (st, t, before) = unsafe { run(&p, fmt, Some(ms)) };
            println!("PROBE {name} (uncancelled {total} ms) cancel at {ms}: {st:?} after {t} ms, cancel before done: {before}");
        }
    }
}
