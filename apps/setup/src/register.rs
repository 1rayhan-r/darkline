//! What makes the install the user's app: the Start menu shortcut, the Apps & features entry
//! (whose uninstall runs `uninstall.exe`), the CLI's folder on the user's PATH, and PDF files:
//! "Open with" and a capable handler in Default apps (`RegisteredApplications`). Nothing is
//! made the default: Windows leaves that to the user, and the app offers it once.
// Shell links, known folders and the environment broadcast are COM and Win32; each block says
// what it relies on.
#![allow(unsafe_code)]

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0, PropVariantClear};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{FOLDERID_Programs, IShellLinkW, KF_FLAG_DEFAULT, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, SHGetKnownFolderPath, SHStrDupW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE};
use windows::core::{HSTRING, Interface, w};
use windows_registry::CURRENT_USER;

use crate::install::{ID, MAKER, NAME, VERSION, WEBSITE, app_exe};

const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

fn uninstall_key() -> String {
    format!(r"{UNINSTALL}\{ID}")
}

fn progid() -> String {
    format!("{ID}.pdf")
}

/// `Start menu\Programs\<Name>.lnk`.
fn shortcut() -> Option<PathBuf> {
    // SAFETY: the known folder's path, copied out and its COM memory freed.
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Programs, KF_FLAG_DEFAULT, None).ok()?;
        let path = PathBuf::from(p.to_string().ok()?);
        CoTaskMemFree(Some(p.0 as *const _));
        Some(path.join(format!("{NAME}.lnk")))
    }
}

pub fn register(root: &Path) -> Result<(), String> {
    let exe = root.join(app_exe());
    let link = shortcut().ok_or("no Start menu folder")?;
    make_shortcut(&link, &exe, root)?;
    let r = |e: windows::core::Error| e.message();
    let key = CURRENT_USER.create(uninstall_key()).map_err(r)?;
    let uninstaller = root.join("uninstall.exe");
    let size_kb = folder_size(root) / 1024;
    let today = {
        // SAFETY: GetLocalTime fills the struct it returns.
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        format!("{:04}{:02}{:02}", t.wYear, t.wMonth, t.wDay)
    };
    for (name, value) in [
        ("DisplayName", NAME.to_string()),
        ("DisplayVersion", VERSION.to_string()),
        ("Publisher", MAKER.to_string()),
        ("DisplayIcon", format!("\"{}\",0", exe.display())),
        ("InstallLocation", root.display().to_string()),
        ("InstallDate", today),
        ("URLInfoAbout", WEBSITE.to_string()),
        ("UninstallString", format!("\"{}\" --uninstall --dir \"{}\"", uninstaller.display(), root.display())),
        ("QuietUninstallString", format!("\"{}\" --uninstall --silent --dir \"{}\"", uninstaller.display(), root.display())),
    ] {
        key.set_string(name, value).map_err(r)?;
    }
    for (name, value) in [("NoModify", 1u32), ("NoRepair", 1), ("EstimatedSize", size_kb.min(u32::MAX as u64) as u32)] {
        key.set_u32(name, value).map_err(r)?;
    }
    add_to_path(&root.join("bin")).map_err(r)?;
    // PDF files: "Open with", and a capable handler Default apps lists.
    let classes = format!(r"Software\Classes\{}", progid());
    CURRENT_USER.create(&classes).and_then(|k| k.set_string("", "PDF document")).map_err(r)?;
    CURRENT_USER.create(format!(r"{classes}\DefaultIcon")).and_then(|k| k.set_string("", format!("\"{}\",0", exe.display()))).map_err(r)?;
    CURRENT_USER.create(format!(r"{classes}\shell\open\command")).and_then(|k| k.set_string("", open_command(&exe))).map_err(r)?;
    CURRENT_USER.create(r"Software\Classes\.pdf\OpenWithProgids").and_then(|k| k.set_string(progid(), "")).map_err(r)?;
    let caps = format!(r"Software\{ID}\Capabilities");
    let k = CURRENT_USER.create(&caps).map_err(r)?;
    k.set_string("ApplicationName", NAME).map_err(r)?;
    k.set_string("ApplicationDescription", reader_i18n::t::setup_tagline()).map_err(r)?;
    CURRENT_USER.create(format!(r"{caps}\FileAssociations")).and_then(|k| k.set_string(".pdf", progid())).map_err(r)?;
    CURRENT_USER.create(r"Software\RegisteredApplications").and_then(|k| k.set_string(NAME, &caps)).map_err(r)?;
    // SAFETY: tells the shell file associations changed; no pointers.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    Ok(())
}

/// Everything `register` made, as far as it can; what it couldn't, as lines for the log.
pub fn unregister(root: &Path) -> Vec<String> {
    let mut errors = Vec::new();
    let mut note = |what: &str, r: Result<(), String>| {
        if let Err(e) = r {
            errors.push(format!("{what}: {e}"));
        }
    };
    let gone = |r: windows::core::Result<()>| r.or_else(|e| if e.code().0 as u32 == 0x8007_0002 { Ok(()) } else { Err(e.message()) });
    if let Some(link) = shortcut() {
        note("Start menu", std::fs::remove_file(&link).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }).map_err(|e| e.to_string()));
    }
    note("Apps & features", gone(CURRENT_USER.remove_tree(uninstall_key())));
    note("PATH", remove_from_path(&root.join("bin")).map_err(|e| e.message()));
    note("PDF files", gone(CURRENT_USER.remove_tree(format!(r"Software\Classes\{}", progid()))));
    note("Open with", CURRENT_USER.create(r"Software\Classes\.pdf\OpenWithProgids").map_or(Ok(()), |k| gone(k.remove_value(progid()))));
    // The app's own key holds only the setup's Capabilities: all of it goes.
    note("Default apps", gone(CURRENT_USER.remove_tree(format!(r"Software\{ID}"))));
    note("Default apps", CURRENT_USER.create(r"Software\RegisteredApplications").map_or(Ok(()), |k| gone(k.remove_value(NAME))));
    // SAFETY: as in `register`.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    errors
}

/// The user's PATH (`HKCU\Environment`), with `dir` added or removed; every open program learns
/// of it, so a new terminal finds the CLI without signing out.
fn add_to_path(dir: &Path) -> windows::core::Result<()> {
    edit_path(dir, true)
}

fn remove_from_path(dir: &Path) -> windows::core::Result<()> {
    edit_path(dir, false)
}

fn edit_path(dir: &Path, add: bool) -> windows::core::Result<()> {
    let env = CURRENT_USER.create("Environment")?;
    let current = env.get_hstring("Path").map(|h| h.to_string_lossy()).unwrap_or_default();
    let dir = dir.display().to_string();
    let same = |p: &str| p.trim_end_matches('\\').eq_ignore_ascii_case(dir.trim_end_matches('\\'));
    let mut parts: Vec<&str> = current.split(';').filter(|p| !p.is_empty() && !same(p)).collect();
    if add {
        parts.push(&dir);
    }
    let next = parts.join(";");
    if next == current {
        return Ok(());
    }
    env.set_expand_string("Path", &next)?;
    // SAFETY: broadcasts a static string; waits at most 2 s on programs that don't answer.
    unsafe {
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(w!("Environment").as_ptr() as isize), SMTO_ABORTIFHUNG, 2000, None);
    }
    Ok(())
}

fn folder_size(root: &Path) -> u64 {
    std::fs::read_dir(root).into_iter().flatten().flatten().map(|e| {
        let p = e.path();
        if p.is_dir() { folder_size(&p) } else { e.metadata().map_or(0, |m| m.len()) }
    }).sum()
}

/// A shortcut at `path` to `target`, with its icon and the app's AppUserModelID, so the taskbar
/// groups the app's window with it.
fn make_shortcut(path: &Path, target: &Path, workdir: &Path) -> Result<(), String> {
    let err = |what: &'static str| move |e: windows::core::Error| format!("{}: {what}: {e}", path.display());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    // SAFETY: joins this thread to COM (a thread already in it keeps its mode); COM calls on an
    // object this function made, with strings that outlive each call.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(err("create"))?;
        link.SetPath(&HSTRING::from(target.as_os_str())).map_err(err("target"))?;
        link.SetWorkingDirectory(&HSTRING::from(workdir.as_os_str())).map_err(err("working folder"))?;
        link.SetIconLocation(&HSTRING::from(target.as_os_str()), 0).map_err(err("icon"))?;
        link.SetDescription(&HSTRING::from(reader_i18n::t::setup_tagline())).map_err(err("description"))?;
        let store: IPropertyStore = link.cast().map_err(err("properties"))?;
        let id = SHStrDupW(&HSTRING::from(ID)).map_err(err("app id"))?;
        let string = PROPVARIANT_0_0 { vt: VT_LPWSTR, Anonymous: PROPVARIANT_0_0_0 { pwszVal: id }, ..Default::default() };
        let mut value = PROPVARIANT { Anonymous: PROPVARIANT_0 { Anonymous: std::mem::ManuallyDrop::new(string) } };
        let set = store.SetValue(&PKEY_AppUserModel_ID, &value);
        let _ = PropVariantClear(&mut value);
        set.map_err(err("app id"))?;
        store.Commit().map_err(err("app id"))?;
        let file: IPersistFile = link.cast().map_err(err("file"))?;
        file.Save(&HSTRING::from(path.as_os_str()), true).map_err(err("save"))?;
    }
    Ok(())
}

/// PDF files' open command: the file after `--`, so a name starting with `-` isn't an option.
fn open_command(exe: &Path) -> String {
    format!("\"{}\" -- \"%1\"", exe.display())
}

#[cfg(test)]
mod tests {
    /// Security (H-2): the file Explorer opens comes after `--`, so a name starting with `-` is
    /// a file to the app, never an option.
    #[test]
    fn the_opened_file_comes_after_a_double_dash() {
        assert_eq!(super::open_command(std::path::Path::new(r"C:\D\app.exe")), r#""C:\D\app.exe" -- "%1""#);
    }
}
