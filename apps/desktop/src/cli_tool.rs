//! Install Command Line Tool… (the app menu, macOS): puts the CLI the bundle carries
//! (`Contents/Helpers/<cli>`, scripts/bundle-macos.sh) on the PATH as a symbolic link, as VS Code
//! and Zed do: into ~/.local/bin when the user's shell has it on its PATH (no password), else
//! /usr/local/bin, through the system's administrator prompt when that folder isn't ours to write.
//! A link, so an update of the app updates the command. It only ever points at the running
//! bundle's own helper, and only when nobody else can change that file (`check`): something on
//! the PATH, and in /usr/local/bin every user's, runs whatever is there.

use crate::app::App;
use crate::brand;
use reader_i18n::t;
use rune::{El, Tx, row};
use rune_kit::{Button, ButtonVariant, Dialog, Kit};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// The command's name: apps/cli/Cargo.toml's `[[bin]]` (build.rs).
const CLI: &str = env!("READER_CLI_BIN");
/// The system's folder for commands every user has, on the PATH by default.
const SYSTEM: &str = "/usr/local/bin";

#[derive(Default)]
pub struct CliTool {
    /// Both folders will do: the helper, and ~/.local/bin.
    choose: Option<(PathBuf, PathBuf)>,
    /// What happened: a title and its words.
    result: Option<(String, String)>,
    /// The worker's answer, while one runs.
    rx: Option<Receiver<Step>>,
}

enum Step {
    Choose(PathBuf, PathBuf),
    Done(Result<PathBuf, String>),
    /// The password prompt was cancelled: nothing to say.
    Cancelled,
}

/// The menu item: checks the helper and finds where it can go, off the main thread (the
/// user's shell starts, and the password prompt waits for them).
pub fn open(s: &mut App, _tx: &mut Tx) {
    work(s, || match helper() {
        Err(e) => Step::Done(Err(e)),
        Ok(target) => match local_bin_on_path() {
            Some(local) => Step::Choose(target, local),
            None => link(&target, Path::new(SYSTEM)),
        },
    });
}

fn work(s: &mut App, f: impl FnOnce() -> Step + Send + 'static) {
    if s.cli_tool.rx.is_some() {
        return;
    }
    let (back, rx) = channel();
    s.cli_tool.rx = Some(rx);
    let waker = s.waker.clone();
    std::thread::spawn(move || {
        let _ = back.send(f());
        if let Some(w) = waker {
            w();
        }
    });
}

/// The worker's answer, when it has one. True when the view changed.
pub fn poll(s: &mut App) -> bool {
    let Some(step) = s.cli_tool.rx.as_ref().and_then(|rx| rx.try_recv().ok()) else { return false };
    let c = &mut s.cli_tool;
    c.rx = None;
    match step {
        Step::Choose(target, local) => c.choose = Some((target, local)),
        Step::Done(Ok(link)) => c.result = Some((t::cli_install_title().to_string(), t::cli_install_done(link.display(), CLI, brand::NAME))),
        Step::Done(Err(e)) => c.result = Some((t::cli_install_title().to_string(), t::cli_install_failed(CLI, e))),
        Step::Cancelled => {}
    }
    true
}

/// The running bundle's own helper, `<bundle>/Contents/Helpers/<cli>`, once `check` passes it.
fn helper() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().and_then(std::fs::canonicalize).map_err(|e| e.to_string())?;
    let contents = exe
        .parent()
        .and_then(Path::parent)
        .filter(|c| c.ends_with("Contents") && c.parent().is_some_and(|b| b.extension().is_some_and(|x| x == "app")))
        .ok_or_else(|| t::cli_install_missing(brand::NAME, CLI))?;
    let target = contents.join("Helpers").join(CLI);
    check(&target)?;
    Ok(target)
}

/// Whether `target` (a canonical path) may go on the PATH: the app stays where it is (not run from
/// the disk image, or a copy macOS translocated), the helper is a regular executable file, not a
/// link that could be pointed elsewhere, and neither it nor a folder above it can be changed by
/// other users: none writable by everyone, and none by a group unless root owns it (as
/// /Applications, root's and the admin group's).
pub(crate) fn check(target: &Path) -> Result<(), String> {
    if target.as_os_str().as_bytes().windows(18).any(|w| w == b"/AppTranslocation/") || read_only(target) {
        return Err(t::cli_install_move(brand::NAME));
    }
    let missing = || t::cli_install_missing(brand::NAME, CLI);
    let m = std::fs::symlink_metadata(target).map_err(|_| missing())?;
    if !m.file_type().is_file() || m.permissions().mode() & 0o111 == 0 {
        return Err(missing());
    }
    for p in target.ancestors() {
        let m = std::fs::symlink_metadata(p).map_err(|e| format!("{}: {e}", p.display()))?;
        let mode = m.permissions().mode();
        if m.file_type().is_symlink() || mode & 0o002 != 0 || (mode & 0o020 != 0 && m.uid() != 0) {
            return Err(t::cli_install_writable(p.display(), CLI));
        }
    }
    Ok(())
}

/// Whether the link in `dir` may point at `target`: `check`, and for every user's folder
/// (/usr/local/bin) a helper root owns, it and every folder above it: in a bundle a user owns
/// (one dragged into /Applications, or in ~/Applications), that user could swap the command every
/// other account runs. The user's own ~/.local/bin takes their own bundle.
pub(crate) fn may_link(target: &Path, dir: &Path) -> Result<(), String> {
    check(target)?;
    if dir == Path::new(SYSTEM) && target.ancestors().any(|p| std::fs::symlink_metadata(p).map_or(true, |m| m.uid() != 0)) {
        // <bundle>/Contents/Helpers/<cli>
        let bundle = target.ancestors().nth(3).unwrap_or(target);
        return Err(t::cli_install_not_root(CLI, bundle.display(), "~/.local/bin"));
    }
    Ok(())
}

/// On a read-only volume: the disk image the app came on.
fn read_only(p: &Path) -> bool {
    let Ok(c) = std::ffi::CString::new(p.as_os_str().as_bytes()) else { return false };
    // SAFETY: statfs fills the zeroed struct it's given from a NUL-terminated path.
    #[allow(unsafe_code)]
    unsafe {
        let mut st: libc::statfs = std::mem::zeroed();
        libc::statfs(c.as_ptr(), &mut st) == 0 && st.f_flags & libc::MNT_RDONLY as u32 != 0
    }
}

/// ~/.local/bin, when the user's shell puts it on the PATH. The app's own PATH, from launchd,
/// never has it: the login shell's, interactive so ~/.zshrc counts too, read after a marker so
/// whatever the shell's files print is skipped, and given five seconds.
fn local_bin_on_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    let local = Path::new(&home).join(".local/bin");
    let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/zsh".into());
    let mut child = Command::new(shell)
        .args(["-ilc", "printf '\\n@PATH@%s\\n' \"$PATH\""])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    while child.try_wait().ok()?.is_none() {
        if start.elapsed() > Duration::from_secs(5) {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = child.wait_with_output().ok()?;
    let path = String::from_utf8_lossy(&out.stdout).lines().find_map(|l| l.strip_prefix("@PATH@").map(str::to_string))?;
    path.split(':').any(|d| Path::new(d.trim_end_matches('/')) == local).then_some(local)
}

/// Links `dir/<cli>` to `target`, replacing what's there: directly when the folder is ours to write
/// (a new link renamed over the old, so the command is never missing), else for /usr/local/bin
/// through the administrator prompt.
fn link(target: &Path, dir: &Path) -> Step {
    // Again now, not only when the menu item opened: the question can wait while the bundle changes.
    if let Err(e) = may_link(target, dir) {
        return Step::Done(Err(e));
    }
    let at = dir.join(CLI);
    let direct = (|| {
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!(".{CLI}.{}", std::process::id()));
        let _ = std::fs::remove_file(&tmp);
        std::os::unix::fs::symlink(target, &tmp)?;
        std::fs::rename(&tmp, &at).inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
    })();
    match direct {
        Ok(()) => Step::Done(Ok(at)),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && dir == Path::new(SYSTEM) => admin(target, &at),
        Err(e) => Step::Done(Err(format!("{}: {e}", dir.display()))),
    }
}

/// The script for the administrator prompt (osascript's `with administrator privileges`, as VS
/// Code's): the paths come in as arguments and AppleScript quotes them for the shell, so no path
/// is ever read as a command.
const ADMIN: &str = "do shell script \"/bin/mkdir -p /usr/local/bin && /bin/ln -sfn \" & quoted form of (item 1 of argv) & \" \" & quoted form of (item 2 of argv) with prompt (item 3 of argv) with administrator privileges";

fn admin(target: &Path, at: &Path) -> Step {
    let prompt = t::cli_install_prompt(brand::NAME, CLI, SYSTEM);
    let out = Command::new("/usr/bin/osascript").args(["-e", "on run argv", "-e", ADMIN, "-e", "end run"]).arg(target).arg(at).arg(prompt).output();
    match out {
        Ok(o) if o.status.success() => Step::Done(Ok(at.to_path_buf())),
        // -128: the user cancelled the prompt.
        Ok(o) if String::from_utf8_lossy(&o.stderr).contains("(-128)") => Step::Cancelled,
        Ok(o) => Step::Done(Err(String::from_utf8_lossy(&o.stderr).trim().to_string())),
        Err(e) => Step::Done(Err(format!("osascript: {e}"))),
    }
}

pub fn is_open(s: &App) -> bool {
    s.cli_tool.choose.is_some() || s.cli_tool.result.is_some()
}

/// Return: the dialog's default, ~/.local/bin (no password), or OK.
pub fn enter(s: &mut App) {
    match s.cli_tool.choose.take() {
        Some((target, local)) => work(s, move || link(&target, &local)),
        None => s.cli_tool.result = None,
    }
}

/// The question (both folders will do) or what happened.
pub fn dialog(s: &App, k: &Kit, layer: &mut Vec<El>) {
    if let Some((_, local)) = &s.cli_tool.choose {
        let close = |s: &mut App| s.cli_tool.choose = None;
        let pick = |dir: PathBuf| {
            move |s: &mut App| {
                let Some((target, _)) = s.cli_tool.choose.take() else { return };
                let dir = dir.clone();
                work(s, move || link(&target, &dir));
            }
        };
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let shown = Path::new("~").join(local.strip_prefix(&home).unwrap_or(local));
        let actions = row()
            .w_full()
            .padding(16.0)
            .gap(8.0)
            .child(Button::new(t::cancel()).variant(ButtonVariant::Ghost).on_press(close).build(k).key("cli-cancel"))
            .child(rune::el().grow(1.0))
            .child(Button::new(t::cli_install_system(SYSTEM)).variant(ButtonVariant::Outline).on_press(pick(PathBuf::from(SYSTEM))).build(k).key("cli-system"))
            .child(Button::new(t::cli_install_local(shown.display())).shortcut("↩").on_press(pick(local.clone())).build(k).key("cli-local"));
        Dialog::new("cli-tool", t::cli_install_title())
            .close_button(false)
            .description(t::cli_install_where(CLI))
            .width(520.0)
            .fit()
            .open(true)
            .on_close(close)
            .child(actions)
            .build(k, layer);
        return;
    }
    let Some((title, words)) = &s.cli_tool.result else { return };
    let close = |s: &mut App| s.cli_tool.result = None;
    let actions = row().w_full().padding(16.0).gap(8.0).child(rune::el().grow(1.0)).child(Button::new(t::ok()).shortcut("↩").on_press(close).build(k).key("cli-ok"));
    Dialog::new("cli-tool-result", title.clone()).close_label(t::close()).description(words.clone()).width(460.0).fit().open(true).on_close(close).child(actions).build(k, layer);
}

#[cfg(test)]
mod tests {
    use super::{CLI, SYSTEM, Step, check, link, may_link};
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    fn helper_in(root: &Path) -> std::path::PathBuf {
        let dir = root.join("A.app/Contents/Helpers");
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("cli");
        std::fs::write(&f, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
        f
    }

    /// The link only ever points at a file nobody else can change: never through a folder others
    /// can write, never at a link, never at something that isn't an executable file.
    #[test]
    fn only_a_helper_nobody_else_can_change_goes_on_the_path() {
        let root = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("cli-tool-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
        let f = helper_in(&root);
        assert_eq!(check(&f), Ok(()));
        // A folder above it writable by everyone (as /tmp): someone else could swap the file.
        let shared = root.join("A.app/Contents");
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(check(&f).is_err(), "a world-writable folder above the helper");
        // Writable by a group that isn't root's.
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o775)).unwrap();
        assert!(check(&f).is_err(), "a group-writable folder its user owns");
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o755)).unwrap();
        // The helper writable by others, or not executable.
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o757)).unwrap();
        assert!(check(&f).is_err(), "a world-writable helper");
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(check(&f).is_err(), "not executable");
        // A link in the helper's place, pointing anywhere.
        std::fs::remove_file(&f).unwrap();
        std::os::unix::fs::symlink("/bin/sh", &f).unwrap();
        assert!(check(&f).is_err(), "a link instead of the helper");
        // A copy macOS translocated (a random folder that goes away).
        assert!(check(Path::new("/private/var/folders/x/AppTranslocation/y/A.app/Contents/Helpers/cli")).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Every user's /usr/local/bin runs whatever the link points at: never a bundle a user (not
    /// root) owns, which that user could swap for everyone else. Checked again when the link is
    /// made: the question can wait while the bundle changes. (Audit deep pass, M-5.)
    #[test]
    fn every_users_path_never_points_into_a_bundle_a_user_owns() {
        use std::os::unix::fs::MetadataExt;
        let root = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("cli-tool-m5-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
        let f = helper_in(&root);
        assert_ne!(std::fs::metadata(&f).unwrap().uid(), 0, "run the tests as a user, not root");
        let bin = root.join("bin");
        assert_eq!(may_link(&f, &bin), Ok(()), "the user's own folder, for their own bundle");
        assert!(may_link(&f, Path::new(SYSTEM)).is_err(), "every user's /usr/local/bin, to a bundle its user can change");
        std::fs::set_permissions(root.join("A.app/Contents"), std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(matches!(link(&f, &bin), Step::Done(Err(_))), "linked a helper that turned unsafe after the check");
        assert!(std::fs::symlink_metadata(bin.join(CLI)).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
