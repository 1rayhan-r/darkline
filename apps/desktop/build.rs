//! macOS: embed an Info.plist in the executable (`__TEXT,__info_plist`) with the name and bundle id
//! from src/brand.rs, so a bare `reader-desktop` (not in a .app) shows the product's name in the
//! menu bar and the Dock instead of its file name. A bundle's own Info.plist takes precedence.
//! Windows: the executable's icon and name (`windows_resources`).

fn main() {
    println!("cargo:rerun-if-changed=src/brand.rs");
    let brand = std::fs::read_to_string("src/brand.rs").expect("src/brand.rs");
    let constant = |name: &str| {
        let line = brand.lines().find(|l| l.starts_with(&format!("pub const {name}: &str = "))).unwrap_or_else(|| panic!("{name} in brand.rs"));
        line.split('"').nth(1).unwrap_or_else(|| panic!("{name} value")).to_string()
    };
    #[cfg(windows)]
    windows_resources(&constant("NAME"));
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let (name, id) = (constant("NAME"), constant("BUNDLE_ID"));
    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>CFBundleName</key><string>{name}</string>\n<key>CFBundleDisplayName</key><string>{name}</string>\n<key>CFBundleIdentifier</key><string>{id}</string>\n<key>NSHighResolutionCapable</key><true/>\n</dict></plist>\n"
    );
    let path = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("Info.plist");
    std::fs::write(&path, plist).expect("write Info.plist");
    println!("cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{}", path.display());
}

/// Windows: the executable's icon, resource 1 (assets/icon/icon.ico; src/main.rs hands it to Rune
/// for the windows), and the name Explorer and Task Manager show, as Hex's build.rs gives its own.
#[cfg(windows)]
fn windows_resources(name: &str) {
    let dir = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let icon = dir.join("assets/icon/icon.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let numeric = version
        .split(['.', '-'])
        .take(3)
        .map(|part| part.parse::<u16>().unwrap_or(0).to_string())
        .chain(std::iter::repeat("0".to_string()))
        .take(4)
        .collect::<Vec<_>>()
        .join(",");
    let script = format!(
        r#"#include <winver.h>
1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILEOS VOS_NT_WINDOWS32
FILETYPE VFT_APP
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "{name}"
      VALUE "ProductName", "{name}"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        icon = icon.display().to_string().replace('\\', "/"),
    );
    let resource = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("app.rc");
    std::fs::write(&resource, script).expect("write the Windows resource script");
    embed_resource::compile(&resource, embed_resource::NONE).manifest_optional().expect("compile the Windows resources");
}
