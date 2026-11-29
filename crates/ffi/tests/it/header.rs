//! The C header the apps include (`include/reader.h`) is what cbindgen makes of the crate's source;
//! `cargo run --example header` in this crate writes it again.

#[test]
fn the_c_header_is_what_cbindgen_makes() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let config = cbindgen::Config::from_file(dir.join("cbindgen.toml")).expect("cbindgen.toml");
    let mut generated = Vec::new();
    cbindgen::generate_with_config(dir, config).expect("the header").write(&mut generated);
    let current = std::fs::read(dir.join("include/reader.h")).unwrap_or_default();
    assert!(current == generated, "crates/ffi/include/reader.h is out of date: cargo run -p {} --example header", env!("CARGO_PKG_NAME"));
}
