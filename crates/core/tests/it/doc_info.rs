//! `DocInfo::has_form`: the app reads form fields (a second parse of the file) only for documents
//! that have them.

use reader_core::Document;

#[test]
fn has_form_says_whether_there_are_fields() {
    let corpus = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    for (f, form) in [("f1040.pdf", true), ("attention.pdf", false)] {
        let path = corpus.join(f);
        if !path.exists() {
            continue;
        }
        assert_eq!(Document::open(&path).unwrap().info().has_form, form, "{f}");
    }
}
