//! Keyboard shortcuts (docs/design.md, Keyboard shortcuts). Each command's default on macOS,
//! Windows and Linux lives with the command in `menu.rs`'s table; this module holds the user's
//! overrides (Settings, saved per platform, only what differs), the chords the system keeps for
//! itself, the few fixed keys that aren't commands, and the matching of a key press to a
//! command. Menus, the ≡ menu, tooltips and `keys::on_key` all ask here, so they always agree.

use crate::menu::{self, Entry};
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
const RESERVED: &[(KeyPlatform, &str, &str)] = &[
    (KeyPlatform::Mac, "cmd+q", "Quit"),
    (KeyPlatform::Mac, "cmd+h", "Hide"),
    (KeyPlatform::Mac, "alt+cmd+h", "Hide Others"),
    (KeyPlatform::Mac, "cmd+m", "Minimize"),
    (KeyPlatform::Mac, "alt+cmd+m", "Minimize All"),
    (KeyPlatform::Mac, "cmd+space", "Spotlight"),
    (KeyPlatform::Mac, "alt+cmd+space", "Spotlight"),
    (KeyPlatform::Mac, "ctrl+cmd+space", "Emoji & Symbols"),
    (KeyPlatform::Mac, "ctrl+space", "Input Sources"),
    (KeyPlatform::Mac, "ctrl+alt+space", "Input Sources"),
    (KeyPlatform::Mac, "cmd+tab", "App Switcher"),
    (KeyPlatform::Mac, "shift+cmd+tab", "App Switcher"),
    (KeyPlatform::Mac, "cmd+backquote", "Window Switcher"),
    (KeyPlatform::Mac, "shift+cmd+backquote", "Window Switcher"),
    (KeyPlatform::Mac, "alt+cmd+escape", "Force Quit"),
    (KeyPlatform::Mac, "shift+cmd+3", "Screenshot"),
    (KeyPlatform::Mac, "shift+cmd+4", "Screenshot"),
    (KeyPlatform::Mac, "shift+cmd+5", "Screenshot"),
    (KeyPlatform::Mac, "ctrl+shift+cmd+3", "Screenshot"),
    (KeyPlatform::Mac, "ctrl+shift+cmd+4", "Screenshot"),
    (KeyPlatform::Mac, "shift+cmd+q", "Log Out"),
    (KeyPlatform::Mac, "ctrl+cmd+q", "Lock Screen"),
    (KeyPlatform::Mac, "ctrl+cmd+f", "Full Screen"),
    (KeyPlatform::Mac, "alt+cmd+d", "Dock"),
    (KeyPlatform::Mac, "cmd+f5", "VoiceOver"),
    (KeyPlatform::Windows, "alt+tab", "Task Switcher"),
    (KeyPlatform::Windows, "alt+shift+tab", "Task Switcher"),
    (KeyPlatform::Windows, "ctrl+alt+tab", "Task Switcher"),
    (KeyPlatform::Windows, "alt+escape", "Windows"),
    (KeyPlatform::Windows, "alt+f4", "Close Window"),
    (KeyPlatform::Windows, "alt+space", "Window Menu"),
    (KeyPlatform::Windows, "ctrl+escape", "Start"),
    (KeyPlatform::Windows, "ctrl+shift+escape", "Task Manager"),
    (KeyPlatform::Windows, "ctrl+alt+delete", "Windows Security"),
    (KeyPlatform::Windows, "f10", "Menu"),
    (KeyPlatform::Windows, "shift+f10", "Context Menu"),
    (KeyPlatform::Windows, "printscreen", "Screenshot"),
    (KeyPlatform::Linux, "alt+tab", "App Switcher"),
    (KeyPlatform::Linux, "alt+shift+tab", "App Switcher"),
    (KeyPlatform::Linux, "ctrl+alt+tab", "System Areas"),
    (KeyPlatform::Linux, "alt+f4", "Close Window"),
    (KeyPlatform::Linux, "alt+f5", "Unmaximize"),
    (KeyPlatform::Linux, "alt+f6", "Window Switcher"),
    (KeyPlatform::Linux, "alt+f7", "Move Window"),
    (KeyPlatform::Linux, "alt+f8", "Resize Window"),
    (KeyPlatform::Linux, "alt+space", "Window Menu"),
    (KeyPlatform::Linux, "ctrl+alt+delete", "Power Off"),
    (KeyPlatform::Linux, "ctrl+alt+t", "Terminal"),
    (KeyPlatform::Linux, "ctrl+alt+left", "Workspaces"),
    (KeyPlatform::Linux, "ctrl+alt+right", "Workspaces"),
    (KeyPlatform::Linux, "ctrl+alt+up", "Workspaces"),
    (KeyPlatform::Linux, "ctrl+alt+down", "Workspaces"),
    (KeyPlatform::Linux, "f10", "Menu"),
    (KeyPlatform::Linux, "printscreen", "Screenshot"),
];

/// Who keeps `sc` on `p`, if the system does.
pub fn reserved(sc: &Shortcut, p: KeyPlatform) -> Option<&'static str> {
    if sc.modifiers().logo && p != KeyPlatform::Mac {
        return Some(if p == KeyPlatform::Windows { "Windows" } else { "the desktop" });
    }
    RESERVED.iter().find(|(q, k, _)| *q == p && parse(k, p).as_ref() == Some(sc)).map(|(_, _, who)| *who)
}

/// Keys that aren't commands and can't be changed: a tab by its place (⌘1–8 and ⌘9 for the
/// last, as browsers; Alt on Windows, as SumatraPDF, where Ctrl+0 and Ctrl+2 fit the page).
pub fn fixed(p: KeyPlatform) -> Vec<(String, Shortcut)> {
    let m = if p == KeyPlatform::Windows { "alt" } else { "mod" };
    (1..=9).filter_map(|n| parse(&format!("{m}+{n}"), p).map(|sc| (if n == 9 { "Show Last Tab".to_string() } else { format!("Show Tab {n}") }, sc))).collect()
}

pub fn parse(k: &str, p: KeyPlatform) -> Option<Shortcut> {
    if k.is_empty() { None } else { Shortcut::parse_on(k, p).ok() }
}

/// The user's changes on this platform: a command's id, and its chord ("" when cleared).
/// Saved under `shortcuts.<platform>` with the other settings, read the first time a shortcut
/// is asked for; only ids whose chord differs from the default are kept.
struct State {
    overrides: HashMap<String, String>,
    /// Each command's chord now, by id: the overrides over the defaults.
    current: HashMap<&'static str, Option<Shortcut>>,
}

fn key() -> String {
    format!("shortcuts.{}", match KeyPlatform::current() {
        KeyPlatform::Mac => "macos",
        KeyPlatform::Windows => "windows",
        KeyPlatform::Linux => "linux",
    })
}

fn state() -> &'static RwLock<State> {
    static STATE: OnceLock<RwLock<State>> = OnceLock::new();
    STATE.get_or_init(|| {
        let overrides = if cfg!(test) { HashMap::new() } else { rune::prefs::Prefs::open(crate::brand::BUNDLE_ID).get(&key()).unwrap_or_default() };
        RwLock::new(State { current: resolve(&overrides), overrides })
    })
}

fn resolve(overrides: &HashMap<String, String>) -> HashMap<&'static str, Option<Shortcut>> {
    let p = KeyPlatform::current();
    menu::entries()
        .iter()
        .filter(|e| e.is_command())
        .map(|e| (e.id(), match overrides.get(e.id()) {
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
    sc.menu_keycaps().join(if cfg!(target_os = "macos") { "" } else { "+" })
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
    {
        let Ok(mut st) = state().write() else { return };
        if sc == default.as_ref() {
            st.overrides.remove(id);
        } else {
            st.overrides.insert(id.to_string(), sc.map(|s| s.to_string()).unwrap_or_default());
        }
        let current = resolve(&st.overrides);
        st.current = current;
    }
    save();
}

/// Every command back to its default.
pub fn reset_all() {
    if let Ok(mut st) = state().write() {
        st.overrides.clear();
        st.current = resolve(&st.overrides);
    }
    save();
}

fn save() {
    if !cfg!(test) {
        let overrides = state().read().map(|s| s.overrides.clone()).unwrap_or_default();
        let mut prefs = rune::prefs::Prefs::open(crate::brand::BUNDLE_ID);
        let saved = if overrides.is_empty() { prefs.remove(&key()) } else { prefs.set(&key(), &overrides) };
        if let Err(e) = saved {
            tracing::warn!("can't save the keyboard shortcuts: {e:?}");
        }
    }
    menu::refresh();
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

#[cfg(test)]
mod tests {
    use super::*;

    const PLATFORMS: [KeyPlatform; 3] = [KeyPlatform::Mac, KeyPlatform::Windows, KeyPlatform::Linux];

    #[test]
    fn every_default_parses_and_none_conflict_or_take_a_system_shortcut() {
        for p in PLATFORMS {
            let mut seen: Vec<(Shortcut, String)> = fixed(p).into_iter().map(|(w, sc)| (sc, w)).collect();
            for e in menu::entries().iter().filter(|e| e.is_command()) {
                let k = e.default_keys().on(p);
                if k.is_empty() {
                    continue;
                }
                let sc = Shortcut::parse_on(k, p).unwrap_or_else(|err| panic!("{p:?} {}: {k}: {err:?}", e.title()));
                assert_eq!(reserved(&sc, p), None, "{p:?} {} takes the system's {k}", e.title());
                if let Some((_, other)) = seen.iter().find(|(s, _)| *s == sc) {
                    panic!("{p:?}: {k} is both {other} and {}", e.title());
                }
                seen.push((sc, e.title().to_string()));
            }
        }
    }

    #[test]
    fn presses_match_by_the_character_typed() {
        let ev = |key: Key, f: fn(&mut rune::Mods)| {
            let mut e = KeyEvent::from(key);
            f(&mut e.mods);
            e
        };
        let p = KeyPlatform::current();
        let primary = |m: &mut rune::Mods| if cfg!(target_os = "macos") { m.cmd = true } else { (m.cmd, m.ctrl) = (true, true) };
        let zoom = parse("mod+plus", p).unwrap();
        assert!(matches(&zoom, &ev(Key::Command('='), primary)));
        assert!(matches(&zoom, &ev(Key::Command('+'), |m| { if cfg!(target_os = "macos") { m.cmd = true } else { (m.cmd, m.ctrl) = (true, true) } m.shift = true })), "⌘+ is ⌘⇧=");
        let redo = parse("mod+shift+z", p).unwrap();
        assert!(matches(&redo, &ev(Key::Command('Z'), |m| { if cfg!(target_os = "macos") { m.cmd = true } else { (m.cmd, m.ctrl) = (true, true) } m.shift = true })));
        assert!(!matches(&redo, &ev(Key::Command('z'), primary)), "no ⇧, no Redo");
        let layout = parse("mod+shift+1", p).unwrap();
        assert!(matches(&layout, &ev(Key::Command('!'), |m| { if cfg!(target_os = "macos") { m.cmd = true } else { (m.cmd, m.ctrl) = (true, true) } m.shift = true })), "⇧1 typed as !");
        let f9 = parse("f9", p).unwrap();
        assert!(matches(&f9, &ev(Key::Function(9), |_| {})));
        assert!(!matches(&f9, &ev(Key::Function(9), |m| m.shift = true)));
    }
}
