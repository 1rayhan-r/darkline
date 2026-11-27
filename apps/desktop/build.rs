//! macOS: embed an Info.plist in the executable (`__TEXT,__info_plist`) with the name and bundle id
//! from src/brand.rs, so a bare `reader-desktop` (not in a .app) shows the product's name in the
//! menu bar and the Dock instead of its file name. A bundle's own Info.plist takes precedence.

fn main() {
    println!("cargo:rerun-if-changed=src/brand.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let brand = std::fs::read_to_string("src/brand.rs").expect("src/brand.rs");
    let constant = |name: &str| {
        let line = brand.lines().find(|l| l.starts_with(&format!("pub const {name}: &str = "))).unwrap_or_else(|| panic!("{name} in brand.rs"));
        line.split('"').nth(1).unwrap_or_else(|| panic!("{name} value")).to_string()
    };
    let (name, id) = (constant("NAME"), constant("BUNDLE_ID"));
    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>CFBundleName</key><string>{name}</string>\n<key>CFBundleDisplayName</key><string>{name}</string>\n<key>CFBundleIdentifier</key><string>{id}</string>\n<key>NSHighResolutionCapable</key><true/>\n</dict></plist>\n"
    );
    let path = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("Info.plist");
    std::fs::write(&path, plist).expect("write Info.plist");
    println!("cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{}", path.display());
}
