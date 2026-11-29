//! Write `include/reader.h` from the crate's source with cbindgen (`tests/it/header.rs` checks it).
//!
//! `cargo run -p derringer-ffi --example header`

fn main() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let config = cbindgen::Config::from_file(dir.join("cbindgen.toml")).expect("cbindgen.toml");
    let mut generated = Vec::new();
    cbindgen::generate_with_config(dir, config).expect("the header").write(&mut generated);
    let path = dir.join("include/reader.h");
    let current = std::fs::read(&path).unwrap_or_default();
    if current != generated {
        std::fs::write(&path, &generated).expect("write the header");
        println!("wrote {}", path.display());
    }
}
