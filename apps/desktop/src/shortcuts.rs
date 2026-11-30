//! Keyboard shortcuts. Each command's default on macOS,
//! Windows and Linux lives with the command in `menu.rs`'s table; this module holds the user's
//! overrides (Settings, saved in the settings file's `[shortcuts]`, only what differs), the chords the system keeps for
//! itself, the few fixed keys that aren't commands, and the matching of a key press to a
//! command. Menus, the ≡ menu, tooltips and `keys::on_key` all ask here, so they always agree.
//!
//! Off macOS the defaults avoid Ctrl+Alt chords (AltGr on Windows, which types characters on most
//! non-US layouts; Ubuntu's terminal is Ctrl+Alt+T), Ctrl+R and Ctrl+L (Reload; full screen in
//! Acrobat, Go to Page in Evince) and `\` (⌥ or AltGr on many layouts). On macOS AppKit's
//! remapping of equivalents a layout can't type stays on, as in Safari (⌘[ is ⌘Ö on German).

use crate::menu::{self, Entry};
use reader_i18n::{Msg, msg, t};
use rune::{Key, KeyEvent, KeyPlatform, Shortcut};
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

/// A command's default chords, in Rune's `Shortcut` syntax (`mod` is ⌘ on macOS, Ctrl
/// elsewhere); "" for none on that platform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keys {
    pub mac: &'static str,
    pub win: &'static str,
    pub linux: &'static str,
}

impl Keys {
    pub const NONE: Keys = Keys { mac: "", win: "", linux: "" };
    pub fn on(&self, p: KeyPlatform) -> &'static str {
        match p {
            KeyPlatform::Mac => self.mac,
            KeyPlatform::Windows => self.win,
            KeyPlatform::Linux => self.linux,
        }
    }
}

/// The same chord on every platform.
pub const fn all(k: &'static str) -> Keys {
    Keys { mac: k, win: k, linux: k }
}

/// One chord per platform.
pub const fn per(mac: &'static str, win: &'static str, linux: &'static str) -> Keys {
    Keys { mac, win, linux }
}

/// Chords the system or desktop keeps (Apple's "Mac keyboard shortcuts" and HIG, Microsoft's
/// "Keyboard shortcuts in Windows", GNOME's HIG and Ubuntu's defaults), with who has them.
/// Defaults never use them, and Settings refuses them. Any chord with the Windows key or Super
/// is the system's too (`reserved`).
const RESERVED: &[(KeyPlatform, &str, Msg)] = &[
    (KeyPlatform::Mac, "cmd+q", msg::QUIT),
    (KeyPlatform::Mac, "cmd+h", msg::SYS_HIDE),
    (KeyPlatform::Mac, "alt+cmd+h", msg::HIDE_OTHERS),
    (KeyPlatform::Mac, "cmd+m", msg::MINIMIZE),
    (KeyPlatform::Mac, "alt+cmd+m", msg::SYS_MINIMIZE_ALL),
    (KeyPlatform::Mac, "cmd+space", msg::SYS_SPOTLIGHT),
    (KeyPlatform::Mac, "alt+cmd+space", msg::SYS_SPOTLIGHT),
    (KeyPlatform::Mac, "ctrl+cmd+space", msg::EMOJI_AND_SYMBOLS),
    (KeyPlatform::Mac, "ctrl+space", msg::SYS_INPUT_SOURCES),
    (KeyPlatform::Mac, "ctrl+alt+space", msg::SYS_INPUT_SOURCES),
    (KeyPlatform::Mac, "cmd+tab", msg::SYS_APP_SWITCHER),
    (KeyPlatform::Mac, "shift+cmd+tab", msg::SYS_APP_SWITCHER),
    (KeyPlatform::Mac, "cmd+backquote", msg::SYS_WINDOW_SWITCHER),
    (KeyPlatform::Mac, "shift+cmd+backquote", msg::SYS_WINDOW_SWITCHER),
    (KeyPlatform::Mac, "alt+cmd+escape", msg::SYS_FORCE_QUIT),
    (KeyPlatform::Mac, "shift+cmd+3", msg::SYS_SCREENSHOT),
    (KeyPlatform::Mac, "shift+cmd+4", msg::SYS_SCREENSHOT),
    (KeyPlatform::Mac, "shift+cmd+5", msg::SYS_SCREENSHOT),
    (KeyPlatform::Mac, "ctrl+shift+cmd+3", msg::SYS_SCREENSHOT),
    (KeyPlatform::Mac, "ctrl+shift+cmd+4", msg::SYS_SCREENSHOT),
    (KeyPlatform::Mac, "shift+cmd+q", msg::SYS_LOG_OUT),
    (KeyPlatform::Mac, "ctrl+cmd+q", msg::SYS_LOCK_SCREEN),
    (KeyPlatform::Mac, "ctrl+cmd+f", msg::SYS_FULL_SCREEN),
    (KeyPlatform::Mac, "alt+cmd+d", msg::SYS_DOCK),
    (KeyPlatform::Mac, "cmd+f5", msg::SYS_VOICEOVER),
    (KeyPlatform::Windows, "alt+tab", msg::SYS_TASK_SWITCHER),
    (KeyPlatform::Windows, "alt+shift+tab", msg::SYS_TASK_SWITCHER),
    (KeyPlatform::Windows, "ctrl+alt+tab", msg::SYS_TASK_SWITCHER),
    (KeyPlatform::Windows, "alt+escape", msg::SYS_WINDOWS),
    (KeyPlatform::Windows, "alt+f4", msg::SYS_CLOSE_WINDOW),
    (KeyPlatform::Windows, "alt+space", msg::SYS_WINDOW_MENU),
    (KeyPlatform::Windows, "ctrl+escape", msg::SYS_START),
    (KeyPlatform::Windows, "ctrl+shift+escape", msg::SYS_TASK_MANAGER),
    (KeyPlatform::Windows, "ctrl+alt+delete", msg::SYS_WINDOWS_SECURITY),
    (KeyPlatform::Windows, "f10", msg::MENU),
    (KeyPlatform::Windows, "shift+f10", msg::SYS_CONTEXT_MENU),
    (KeyPlatform::Windows, "printscreen", msg::SYS_SCREENSHOT),
    (KeyPlatform::Linux, "alt+tab", msg::SYS_APP_SWITCHER),
    (KeyPlatform::Linux, "alt+shift+tab", msg::SYS_APP_SWITCHER),
    (KeyPlatform::Linux, "ctrl+alt+tab", msg::SYS_SYSTEM_AREAS),
    (KeyPlatform::Linux, "alt+f4", msg::SYS_CLOSE_WINDOW),
    (KeyPlatform::Linux, "alt+f5", msg::SYS_UNMAXIMIZE),
    (KeyPlatform::Linux, "alt+f6", msg::SYS_WINDOW_SWITCHER),
    (KeyPlatform::Linux, "alt+f7", msg::SYS_MOVE_WINDOW),
    (KeyPlatform::Linux, "alt+f8", msg::SYS_RESIZE_WINDOW),
    (KeyPlatform::Linux, "alt+space", msg::SYS_WINDOW_MENU),
    (KeyPlatform::Linux, "ctrl+alt+delete", msg::SYS_POWER_OFF),
    (KeyPlatform::Linux, "ctrl+alt+t", msg::SYS_TERMINAL),
    (KeyPlatform::Linux, "ctrl+alt+left", msg::SYS_WORKSPACES),
    (KeyPlatform::Linux, "ctrl+alt+right", msg::SYS_WORKSPACES),
    (KeyPlatform::Linux, "ctrl+alt+up", msg::SYS_WORKSPACES),
    (KeyPlatform::Linux, "ctrl+alt+down", msg::SYS_WORKSPACES),
    (KeyPlatform::Linux, "f10", msg::MENU),
    (KeyPlatform::Linux, "printscreen", msg::SYS_SCREENSHOT),
];

/// Who keeps `sc` on `p`, if the system does.
pub fn reserved(sc: &Shortcut, p: KeyPlatform) -> Option<&'static str> {
    if sc.modifiers().logo && p != KeyPlatform::Mac {
        return Some(if p == KeyPlatform::Windows { t::sys_windows_itself() } else { t::sys_the_desktop() });
    }
    RESERVED.iter().find(|(q, k, _)| *q == p && parse(k, p).as_ref() == Some(sc)).map(|(_, _, who)| who.text())
}

/// Keys that aren't commands and can't be changed: a tab by its place (⌘1–8 and ⌘9 for the
/// last, as browsers; Alt on Windows, as SumatraPDF, where Ctrl+0 and Ctrl+2 fit the page).
pub fn fixed(p: KeyPlatform) -> Vec<(String, Shortcut)> {
    let m = if p == KeyPlatform::Windows { "alt" } else { "mod" };
    (1..=9).filter_map(|n| parse(&format!("{m}+{n}"), p).map(|sc| (if n == 9 { t::show_last_tab().to_string() } else { t::show_tab_n(n) }, sc))).collect()
}

/// ⌘K (Ctrl+K): the command palette's second chord, as in OpenCode, beside All commands…'s own.
pub fn palette_alias() -> Option<Shortcut> {
    parse("mod+k", KeyPlatform::current())
}

pub fn parse(k: &str, p: KeyPlatform) -> Option<Shortcut> {
    if k.is_empty() { None } else { Shortcut::parse_on(k, p).ok() }
}

/// The user's changes on this platform: a command's id, and its chord ("" or "none" when
/// cleared). The settings file's `[shortcuts]` (every platform) under `[shortcuts.<platform>]`
/// (this one), read the first time a shortcut is asked for; only what differs is kept.
struct State {
    overrides: HashMap<String, String>,
    /// Each command's chord now, by id: the overrides over the defaults.
    current: HashMap<&'static str, Option<Shortcut>>,
}

/// This platform's table in the settings file.
fn table() -> String {
    format!("shortcuts.{}", match KeyPlatform::current() {
        KeyPlatform::Mac => "macos",
        KeyPlatform::Windows => "windows",
        KeyPlatform::Linux => "linux",
    })
}

fn read() -> State {
    let platforms = ["macos", "windows", "linux"];
    let mut overrides: HashMap<String, String> = crate::config::entries("shortcuts").into_iter().filter(|(id, _)| !platforms.contains(&id.as_str())).collect();
    overrides.extend(crate::config::entries(&table()));
    State { current: resolve(&overrides), overrides }
}

fn state() -> &'static RwLock<State> {
    static STATE: OnceLock<RwLock<State>> = OnceLock::new();
    STATE.get_or_init(|| RwLock::new(read()))
}

/// The settings file changed on disk: its shortcuts, in use and in the menu bar.
pub fn reread() {
    if let Ok(mut st) = state().write() {
        *st = read();
    }
    menu::refresh();
}

fn resolve(overrides: &HashMap<String, String>) -> HashMap<&'static str, Option<Shortcut>> {
    let p = KeyPlatform::current();
    menu::entries()
        .iter()
        .filter(|e| e.is_command())
        .map(|e| (e.id(), match overrides.get(e.id()) {
            Some(k) if k == "none" => None,
        Some(k) => parse(k, p),
            None => parse(e.default_keys().on(p), p),
        }))
        .collect()
}

/// The chord that runs command `id` now, if any.
pub fn of(id: &str) -> Option<Shortcut> {
    state().read().ok()?.current.get(id).cloned().flatten()
}

/// Whether `id` has the user's chord rather than its default.
pub fn is_changed(id: &str) -> bool {
    state().read().is_ok_and(|s| s.overrides.contains_key(id))
}

pub fn any_changed() -> bool {
    state().read().is_ok_and(|s| !s.overrides.is_empty())
}

/// `sc` as menus and tooltips write it here: "⇧⌘G" on macOS, "Ctrl+Shift+G" elsewhere.
pub fn caps(sc: &Shortcut) -> String {
    keycaps(sc).join(if cfg!(target_os = "macos") { "" } else { "+" })
}

/// `sc`'s keycaps, their names in the interface's language off macOS (Strg, Umschalt: Rune
/// asks `i18n` through `Label::Key`).
pub fn keycaps(sc: &Shortcut) -> Vec<String> {
    sc.menu_keycaps()
}

/// Command `id`'s chord as a tooltip writes it, or "" without one.
pub fn label(id: &str) -> String {
    of(id).map(|sc| caps(&sc)).unwrap_or_default()
}

/// Gives command `id` the chord `sc` (None: no chord), saves the change, and puts it in the
/// menu bar. A chord equal to the default removes the override.
pub fn set(id: &str, sc: Option<&Shortcut>) {
    let p = KeyPlatform::current();
    let Some(e) = menu::entries().iter().find(|e| e.id() == id) else { return };
    let default = parse(e.default_keys().on(p), p);
    // This platform's table: the default again where `[shortcuts]` changes it for every platform.
    let shared = crate::config::entries("shortcuts").into_iter().any(|(k, _)| k == id);
    let spec = match sc {
        _ if sc == default.as_ref() && !shared => None,
        _ if sc == default.as_ref() => Some(e.default_keys().on(p).to_string()).filter(|k| !k.is_empty()).or(Some("none".into())),
        Some(sc) => Some(sc.to_string()),
        None => Some("none".into()),
    };
    crate::config::set(&format!("{}.{id}", table()), spec.as_deref());
    reread();
}

/// Every command back to its default here: this platform's table, and what `[shortcuts]`
/// changes for every platform (the other platforms' tables stay).
pub fn reset_all() {
    for (id, _) in crate::config::entries("shortcuts") {
        crate::config::set(&format!("shortcuts.{id}"), None::<&str>);
    }
    crate::config::set(&table(), None::<&str>);
    reread();
}

/// The shortcuts in the settings file that are ignored, in words: an id that isn't a command,
/// a chord that doesn't read.
pub fn problems() -> Vec<String> {
    let p = KeyPlatform::current();
    let mut out = Vec::new();
    let mut check = |table: &str| {
        for (id, k) in crate::config::entries(table) {
            if ["macos", "windows", "linux"].contains(&id.as_str()) && table == "shortcuts" {
                continue;
            }
            let key = format!("{table}.{id}");
            if menu::by_id(&id).is_none() {
                out.push(t::settings_file_not_command(&key));
            } else if !(k.is_empty() || k == "none" || parse(&k, p).is_some()) {
                out.push(t::settings_file_not_shortcut(&key, &k));
            }
        }
    };
    check("shortcuts");
    check(&table());
    out
}

/// What `sc` is taken by now, other than command `except`: a command (its id and name), a
/// fixed key, or the system.
pub enum Taken {
    Command(&'static str, &'static str),
    Fixed(String),
    System(&'static str),
}

pub fn taken(sc: &Shortcut, except: &str) -> Option<Taken> {
    let p = KeyPlatform::current();
    if let Some(who) = reserved(sc, p) {
        return Some(Taken::System(who));
    }
    if let Some((what, _)) = fixed(p).into_iter().find(|(_, f)| f == sc) {
        return Some(Taken::Fixed(what));
    }
    if palette_alias().as_ref() == Some(sc) {
        return Some(Taken::Fixed(t::all_commands().trim_end_matches('…').trim_end().to_string()));
    }
    menu::entries().iter().filter(|e| e.is_command() && e.id() != except).find(|e| of(e.id()).as_ref() == Some(sc)).map(|e| Taken::Command(e.id(), e.name()))
}

/// The US characters a shifted key types, for presses reported by the character typed.
const SHIFTED: &[(char, char)] = &[('1', '!'), ('2', '@'), ('3', '#'), ('4', '$'), ('5', '%'), ('6', '^'), ('7', '&'), ('8', '*'), ('9', '('), ('0', ')'), ('-', '_'), ('=', '+'), ('[', '{'), (']', '}'), ('\\', '|'), (';', ':'), ('\'', '"'), (',', '<'), ('.', '>'), ('/', '?'), ('`', '~')];

fn us_char(name: &str) -> Option<char> {
    let c = match name {
        "minus" => '-',
        "equal" => '=',
        "bracketleft" => '[',
        "bracketright" => ']',
        "backslash" => '\\',
        "semicolon" => ';',
        "quote" => '\'',
        "comma" => ',',
        "period" => '.',
        "slash" => '/',
        "backquote" => '`',
        n if n.len() == 1 => n.chars().next()?,
        _ => return None,
    };
    Some(c)
}

/// Whether the press `ev` is `sc`. Letters, digits and punctuation match by the character
/// typed, as AppKit matches a menu's key equivalents (⌘Z is the key that types "z" on any
/// layout); named keys by name. ⌘+ is ⌘= with ⇧, so Zoom In takes both.
pub fn matches(sc: &Shortcut, ev: &KeyEvent) -> bool {
    let want = sc.modifiers();
    let m = ev.mods;
    let full = sc.to_string();
    let name = full.rsplit('+').next().unwrap_or_default();
    let named = match (name, &ev.key) {
        ("tab", Key::Tab) | ("left", Key::Left) | ("right", Key::Right) | ("up", Key::Up) | ("down", Key::Down) => true,
        ("home", Key::Home) | ("end", Key::End) | ("pageup", Key::PageUp) | ("pagedown", Key::PageDown) => true,
        ("escape", Key::Escape) | ("enter", Key::Enter) | ("backspace", Key::Backspace) | ("delete", Key::Delete) => true,
        (n, Key::Function(f)) => n.strip_prefix('f').and_then(|d| d.parse::<u8>().ok()) == Some(*f),
        _ => false,
    };
    let logo = cfg!(target_os = "macos") || want.logo == m.logo;
    if !(want.alt == m.alt && want.cmd == m.cmd && want.ctrl == m.ctrl && logo) {
        return false;
    }
    if named {
        return want.shift == m.shift;
    }
    let typed = match &ev.key {
        Key::Command(c) => *c,
        Key::Text(t) if t.chars().count() == 1 => t.chars().next().unwrap_or_default(),
        _ => return false,
    };
    let Some(base) = us_char(name) else { return false };
    let typed = typed.to_ascii_lowercase();
    if typed == base {
        return want.shift == m.shift || (base == '=' && m.shift);
    }
    // A shifted digit or symbol, reported by what it types ("!" for ⇧1).
    SHIFTED.iter().any(|&(k, s)| k == base && s == typed) && (want.shift || base == '=')
}

/// The command a press is, if any.
pub fn command_for(ev: &KeyEvent) -> Option<&'static Entry> {
    let st = state().read().ok()?;
    menu::entries().iter().filter(|e| e.is_command()).find(|e| st.current.get(e.id()).cloned().flatten().is_some_and(|sc| matches(&sc, ev)))
}

/// Whether the press `ev` is command `id`'s chord now.
pub fn is(id: &str, ev: &KeyEvent) -> bool {
    of(id).is_some_and(|sc| matches(&sc, ev))
}

/// The tab a press selects by place (`fixed`): 0–7, or `usize::MAX` for the last.
pub fn tab_for(ev: &KeyEvent) -> Option<usize> {
    fixed(KeyPlatform::current()).into_iter().enumerate().find(|(_, (_, sc))| matches(sc, ev)).map(|(i, _)| if i == 8 { usize::MAX } else { i })
}
