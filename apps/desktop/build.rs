//! macOS: embed an Info.plist in the executable (`__TEXT,__info_plist`) with the name and bundle id
//! from src/brand.rs, so a bare `reader-desktop` (not in a .app) shows the product's name in the
//! menu bar and the Dock instead of its file name. A bundle's own Info.plist takes precedence.
//! Windows: the executable's icon, name and manifest, and the DLLs it loads late (`windows_resources`).
//! Every platform: the crates About's Acknowledgements lists (`acknowledgements`).

fn main() {
    acknowledgements();
    cli_name();
    ocr_models();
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

/// `OUT_DIR/ocr_models.rs`: where text recognition's default models come from and their SHA-256,
/// as crates/ocr/scripts/fetch-models.sh pins them (`src/ocr_models.rs` fetches them on Windows).
fn ocr_models() {
    let script = "../../crates/ocr/scripts/fetch-models.sh";
    println!("cargo:rerun-if-changed={script}");
    let text = std::fs::read_to_string(script).expect("crates/ocr/scripts/fetch-models.sh");
    let base = text.lines().find_map(|l| l.strip_prefix("BASE=")).expect("BASE= in fetch-models.sh");
    let files: Vec<String> = text
        .lines()
        .filter_map(|l| l.strip_prefix("fetch PP-OCRv6_small_"))
        .map(|l| {
            let mut w = l.split_whitespace();
            let (kind, file, sha) = (w.next().unwrap(), w.next().unwrap(), w.next().unwrap());
            format!("(\"PP-OCRv6_small_{kind}\", \"{file}\", \"{sha}\")")
        })
        .collect();
    assert_eq!(files.len(), 4, "fetch-models.sh pins PP-OCRv6 small's four files");
    let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("ocr_models.rs");
    std::fs::write(out, format!("const BASE: &str = \"{base}\";\nconst FILES: [(&str, &str, &str); 4] = [{}];\n", files.join(", "))).unwrap();
}

/// `READER_CLI_BIN`: the CLI's file name, from apps/cli/Cargo.toml's `[[bin]]` (where it's spelled),
/// for the command Install Command Line Tool links (src/cli_tool.rs).
fn cli_name() {
    println!("cargo:rerun-if-changed=../cli/Cargo.toml");
    let toml = std::fs::read_to_string("../cli/Cargo.toml").expect("apps/cli/Cargo.toml");
    let bin = toml.split("[[bin]]").nth(1).expect("[[bin]] in apps/cli/Cargo.toml");
    let name = bin.lines().find_map(|l| l.trim().strip_prefix("name")?.trim().strip_prefix('=')?.trim().strip_prefix('"')?.split('"').next()).expect("[[bin]] name");
    println!("cargo:rustc-env=READER_CLI_BIN={name}");
}

/// `OUT_DIR/acknowledgements.tsv`: every third-party crate this build links (for the target being
/// built, normal dependencies), its version and licence, a crate a line, from `cargo metadata`.
/// Made again whenever Cargo.lock changes, so it can't drift from what's built. Vendored crates
/// (`vendor/`) count as third-party; the workspace's own don't. If cargo can't say, the list is
/// empty and About names no count.
fn acknowledgements() {
    let root = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    println!("cargo:rerun-if-changed={}", root.join("Cargo.lock").display());
    let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("acknowledgements.tsv");
    let target = std::env::var("TARGET").unwrap();
    let meta = std::process::Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args(["metadata", "--format-version", "1", "--locked", "--offline", "--filter-platform", &target])
        .current_dir(&root)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| serde_json::from_slice::<serde_json::Value>(&o.stdout).ok());
    let rows = meta.as_ref().map(third_party).unwrap_or_else(|| {
        println!("cargo:warning=cargo metadata failed: About's Acknowledgements will be empty");
        Vec::new()
    });
    std::fs::write(&out, rows.iter().map(|r| format!("{r}\n")).collect::<String>()).expect("write acknowledgements.tsv");
}

/// The crates reader-desktop depends on, through normal dependencies, outside the workspace's own:
/// `name\tversion\tlicence`, sorted.
fn third_party(meta: &serde_json::Value) -> Vec<String> {
    use std::collections::{BTreeSet, HashMap};
    let s = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
    let root = s(&meta["workspace_root"]);
    let vendor = format!("{root}/vendor/");
    let packages: HashMap<String, &serde_json::Value> = meta["packages"].as_array().into_iter().flatten().map(|p| (s(&p["id"]), p)).collect();
    let nodes: HashMap<String, &serde_json::Value> = meta["resolve"]["nodes"].as_array().into_iter().flatten().map(|n| (s(&n["id"]), n)).collect();
    let Some(start) = packages.values().find(|p| p["name"] == "reader-desktop").map(|p| s(&p["id"])) else { return Vec::new() };
    let (mut seen, mut todo) = (BTreeSet::new(), vec![start]);
    while let Some(at) = todo.pop() {
        if !seen.insert(at.clone()) {
            continue;
        }
        for d in nodes.get(&at).and_then(|n| n["deps"].as_array()).into_iter().flatten() {
            if d["dep_kinds"].as_array().is_some_and(|k| k.iter().any(|k| k["kind"].is_null())) {
                todo.push(s(&d["pkg"]));
            }
        }
    }
    let rows: BTreeSet<String> = seen
        .iter()
        .filter_map(|id| packages.get(id))
        .filter(|p| !p["source"].is_null() || s(&p["manifest_path"]).starts_with(&vendor))
        .map(|p| {
            let licence = p["license"].as_str().map(|l| l.replace('/', " OR ")).unwrap_or_else(|| "see its licence file".into());
            format!("{}\t{}\t{licence}", s(&p["name"]), s(&p["version"]))
        })
        .collect();
    rows.into_iter().collect()
}

/// Windows: the executable's icon, resource 1 (assets/icon/icon.ico; src/main.rs hands it to Rune
/// for the windows), and the name Explorer and Task Manager show, as Hex's build.rs gives its own.
#[cfg(windows)]
fn windows_resources(name: &str) {
    let dir = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let icon = dir.join("assets/icon/icon.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    // The segment heap and per-monitor DPI (app.manifest).
    let manifest = dir.join("app.manifest");
    println!("cargo:rerun-if-changed={}", manifest.display());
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
1 24 "{manifest}"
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
        manifest = manifest.display().to_string().replace('\\', "/"),
    );
    let resource = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("app.rc");
    std::fs::write(&resource, script).expect("write the Windows resource script");
    embed_resource::compile(&resource, embed_resource::NONE).manifest_optional().expect("compile the Windows resources");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // OpenGL (wgpu's fallback) and Winsock are imported but not called opening a PDF on
        // Direct3D 12: they load when first called. And DLLs only from System32, not the app's
        // folder or the current one.
        println!("cargo:rustc-link-lib=delayimp");
        for dll in ["opengl32.dll", "ws2_32.dll"] {
            println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{dll}");
        }
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
}