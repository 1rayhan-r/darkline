//! The interface's language: the words come from `reader-i18n` (`reader_i18n::t`), one function
//! per message of `crates/i18n/locales/en.ftl` (docs/decisions.md, "Languages"). Settings'
//! choice, else the system's, at launch; a new choice applies at once: the next view is in it,
//! Rune's own words (field menus, the macOS standard menus, caption buttons) with it, and on
//! macOS the menu bar is sent again.

use crate::app::App;
use crate::brand;
use reader_i18n::{Language, t};
use rune::{Direction, Label, PopupItem, PopupMenu, Tx};
use std::sync::atomic::{AtomicU8, Ordering};

/// Settings' choice in Rune's prefs: a language's tag; none follows the system.
const PREF: &str = "language";

/// Settings' choice: 0 follows the system, else 1 + the language's place in `Language::all`.
static CHOSEN: AtomicU8 = AtomicU8::new(0);

/// The language being worked out on a thread (`start`), for `init`.
static PENDING: std::sync::Mutex<Option<std::thread::JoinHandle<Picked>>> = std::sync::Mutex::new(None);

/// Settings' choice, and the language in use.
type Picked = (Option<Language>, Language);

fn pick_now() -> Picked {
    let saved: Option<String> = rune::prefs::Prefs::open(brand::BUNDLE_ID).get(PREF);
    let chosen = saved.as_deref().and_then(Language::from_tag);
    (chosen, resolve(chosen))
}

/// First thing in `main`: Settings' choice, else the system's languages (`READER_LANGUAGE=de`
/// overrides both, for captures and checks), worked out on a thread. macOS's first
/// `NSLocale.preferredLanguages` takes 2–3 ms, which now overlaps the rest of the launch.
pub fn start() {
    let handle = std::thread::Builder::new().name("language".into()).spawn(pick_now);
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = handle.ok();
}

/// Before anything shows words (the menu bar is the first): the language `start` worked out
/// (on the spot if it didn't run), in use from here on.
pub fn init() {
    let pending = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take();
    let (chosen, language) = pending.and_then(|h| h.join().ok()).unwrap_or_else(pick_now);
    CHOSEN.store(chosen.map_or(0, place), Ordering::Relaxed);
    apply(language);
    rune::set_labels(label);
}

fn place(l: Language) -> u8 {
    Language::all().position(|x| x == l).map_or(0, |i| i as u8 + 1)
}

/// Settings' choice; `None` follows the system.
pub fn chosen() -> Option<Language> {
    CHOSEN.load(Ordering::Relaxed).checked_sub(1).and_then(|i| Language::all().nth(i as usize))
}

fn resolve(chosen: Option<Language>) -> Language {
    let forced = std::env::var(brand::env_var("LANGUAGE")).ok().and_then(|tag| Language::from_tag(&tag));
    forced.or(chosen).unwrap_or_else(|| reader_i18n::pick(reader_i18n::system_languages().iter().map(String::as_str)))
}

fn apply(l: Language) {
    l.set();
    rune::labels::set_locale(l.tag());
    rune::labels::set_direction(direction());
}

/// The way the interface's language reads: the window lays out in it (the pages keep theirs).
pub fn direction() -> Direction {
    if Language::current().rtl() { Direction::Rtl } else { Direction::Ltr }
}

/// Settings picked `chosen` (`None`: the system's language): saved, and in use from the next view.
pub fn choose(chosen: Option<Language>) {
    CHOSEN.store(chosen.map_or(0, place), Ordering::Relaxed);
    let mut prefs = rune::prefs::Prefs::open(brand::BUNDLE_ID);
    let saved = match chosen {
        Some(l) => prefs.set(PREF, l.tag()),
        None => prefs.remove(PREF),
    };
    if let Err(e) = saved {
        tracing::warn!("can't save the language: {e}");
    }
    let l = resolve(chosen);
    tracing::info!("interface language {}", l.tag());
    apply(l);
    // macOS: the menu bar again, in the new language.
    crate::menu::refresh();
}

/// What Settings' Language button says.
pub fn choice_name() -> String {
    match chosen() {
        Some(l) => l.name().to_string(),
        None => t::language_system_is(Language::current().name()),
    }
}

/// Settings' Language menu: the system's, then every language in its own name.
pub fn menu(tx: &mut Tx) {
    let chosen = chosen();
    let mut m = PopupMenu::new().item(PopupItem::new("system", t::language_system()).checked(chosen.is_none())).separator();
    for l in Language::all() {
        m = m.item(PopupItem::new(l.tag(), l.name()).checked(chosen == Some(l)));
    }
    tx.popup_menu(m, "language", |_: &mut App, picked, _tx: &mut Tx| match picked {
        Some("system") => choose(None),
        Some(tag) => choose(Language::from_tag(tag)),
        None => {}
    });
}

/// A keycap as the interface's language names it (off macOS, where keys have words): Rune's
/// English word for it in, the language's out (`Ctrl` is `Strg` in German). Every shortcut the
/// window writes goes through here (`shortcuts::caps`, `shortcuts::keycaps`).
pub fn keycap(cap: &str) -> &str {
    match cap {
        "Ctrl" => t::key_ctrl(),
        "Alt" => t::key_alt(),
        "Shift" => t::key_shift(),
        "Super" => t::key_super(),
        "Win" => t::key_win(),
        "Space" => t::key_space(),
        "Return" => t::key_return(),
        "Tab" => t::key_tab(),
        "Esc" => t::key_esc(),
        "Backspace" => t::key_backspace(),
        "Delete" => t::key_delete(),
        "Ins" => t::key_insert(),
        "Home" => t::key_home(),
        "End" => t::key_end(),
        "Page Up" => t::key_page_up(),
        "Page Down" => t::key_page_down(),
        "Left" => t::key_left(),
        "Right" => t::key_right(),
        "Up" => t::key_up(),
        "Down" => t::key_down(),
        other => other,
    }
}

/// How wide a drawn pop-up menu (Linux) must be for its longest item and shortcut, estimated
/// from the characters (CJK twice as wide), between rune-kit's 160 pt and 480.
pub fn menu_width(entries: &[rune::PopupEntry]) -> f32 {
    let w = |s: &str| s.chars().map(|c| if (c as u32) >= 0x1100 && !c.is_alphabetic() || ('\u{2E80}'..='\u{FFEF}').contains(&c) { 13.0 } else { 7.2 }).sum::<f32>();
    let widest = entries
        .iter()
        .map(|e| match e {
            rune::PopupEntry::Item(i) => w(i.title()) + i.key_equivalent_shortcut().map_or(0.0, |sc| w(&crate::shortcuts::caps(sc)) + 24.0),
            rune::PopupEntry::Submenu { title, .. } => w(title) + 24.0,
            _ => 0.0,
        })
        .fold(0.0, f32::max);
    (widest + 56.0).clamp(160.0, 480.0)
}

/// Rune's own words, in the interface's language.
fn label(l: Label<'_>) -> Option<String> {
    let words: &str = match l {
        Label::Cut => t::cut(),
        Label::Copy => t::copy(),
        Label::Paste => t::paste(),
        Label::SelectAll => t::select_all(),
        Label::Undo => t::undo(),
        Label::Redo => t::redo(),
        Label::LearnSpelling => t::learn_spelling(),
        Label::NoGuesses => t::no_guesses(),
        Label::Spellcheck => t::spellcheck(),
        Label::SpellcheckLanguages => t::spellcheck_languages(),
        Label::Menu(name) => Some(crate::menu::menu_name(name)).filter(|n| !n.is_empty())?,
        Label::Minimize => t::minimize(),
        Label::Maximize => t::maximize(),
        Label::Restore => t::restore(),
        Label::Zoom => t::window_zoom(),
        Label::Close => t::close(),
        Label::BringAllToFront => t::bring_all_to_front(),
        Label::StartDictation => t::start_dictation(),
        Label::EmojiAndSymbols => t::emoji_and_symbols(),
        Label::About(app) => return Some(t::about_app(app)),
        Label::Services => t::services(),
        Label::Hide(app) => return Some(t::hide_app(app)),
        Label::HideOthers => t::hide_others(),
        Label::ShowAll => t::show_all(),
        Label::Quit(app) => return Some(t::quit_app(app)),
        Label::MoreNestedLines(n) => return Some(t::more_nested_lines(n as u64)),
        Label::OpenLink => t::open_link(),
        Label::CopyLink => t::copy_link(),
        Label::SaveImageAs => t::save_image_as(),
        Label::CopyImage => t::copy_image(),
        Label::CopyImageAddress => t::copy_image_address(),
        _ => return None,
    };
    Some(words.to_owned())
}

#[cfg(test)]
mod tests {
    /// Calls that put words on screen (or in a dialog's title or an error the app shows), each
    /// followed by the string it shows. English written into one of them is English no
    /// translation reaches: it belongs in en.ftl, through `t::`.
    const SINKS: &[&str] = &[
        ".help(", ".label(", ".description(", ".placeholder(", "text(", "Button::new(", "IconButton::new(", "Dialog::new(", "PopupItem::new(", "SegmentedControl::new(&[",
        "Popover::new(", "error = Some(", "set_error(s, ", "notes.push(", ".submenu(", "Failure::new(", "notice(",
    ];
    /// Words that aren't the interface's language: key names.
    const ALLOWED: &[&str] = &["Esc"];

    /// The English literals passed to a sink in `src`, before its tests: (line, literal).
    fn hard_coded(src: &str) -> Vec<(usize, String)> {
        let body = src.split("#[cfg(test)]").next().unwrap_or(src);
        let mut found = Vec::new();
        for (n, line) in body.lines().enumerate() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            for sink in SINKS {
                let mut from = 0;
                while let Some(at) = line[from..].find(sink).map(|i| from + i) {
                    from = at + sink.len();
                    // A whole call: `text(`, not `context(`.
                    let before = line[..at].chars().next_back();
                    if sink.starts_with(|c: char| c.is_ascii_alphabetic()) && before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    // Every string in its arguments (`if a { "x" } else { "y" }` too), but a key's
                    // name (`cfg!(target_os = "macos")`) and, for the calls whose first string is
                    // an id, that one.
                    let skip_first = ["Dialog::new(", "PopupItem::new(", "Popover::new("].contains(sink);
                    // Rune's `text` shows its first argument; a function of another kind called
                    // `text(vars, "key")` isn't words.
                    let first = line[from..].trim_start();
                    if *sink == "text(" && !(first.starts_with('"') || first.starts_with("format!(") || first.starts_with("if ")) {
                        continue;
                    }
                    for (i, (lit, after_eq)) in literals(&line[from..]).into_iter().enumerate() {
                        if (i == 0 && skip_first) || after_eq {
                            continue;
                        }
                        if lit.chars().any(|c| c.is_alphabetic()) && !ALLOWED.contains(&lit.as_str()) && !lit.starts_with('{') {
                            found.push((n + 1, lit));
                        }
                    }
                }
            }
        }
        found
    }

    /// The string literals in a call's arguments (`rest` starts after its open paren), up to its
    /// close, each with whether it isn't words: a `name = "value"` (a cfg), or what `keycap` and
    /// `shortcuts::label` take (Rune's key name, a command's id).
    fn literals(rest: &str) -> Vec<(String, bool)> {
        let (mut depth, mut out, mut chars) = (1, Vec::new(), rest.char_indices().peekable());
        while let Some((i, c)) = chars.next() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                '"' => {
                    let mut lit = String::new();
                    while let Some((_, c)) = chars.next() {
                        match c {
                            '\\' => lit.extend(chars.next().map(|(_, c)| c)),
                            '"' => break,
                            c => lit.push(c),
                        }
                    }
                    let before = rest[..i].trim_end();
                    out.push((lit, before.ends_with('=') || before.ends_with("keycap(") || before.ends_with("label(")));
                }
                _ => {}
            }
        }
        out
    }

    #[test]
    fn the_scan_finds_english_in_the_interface() {
        let src = "text(\"Open a PDF\")\n.help(format!(\"Add {name}\"))\nPopupItem::new(\"copy\", \"Copy\")\nDialog::new(\"x\", format!(\"Encrypt {n}\"))\n.context(\"fine\")\ntext(t::open())\n.key(\"page\")\n.help(\"Esc\")\n// text(\"a comment\")\nPopupItem::new(p.to_string(), t::zoom_percent(p))\n.help(if cfg!(target_os = \"macos\") { \"Set by macOS\" } else { \"\" }).key(\"x\")\n#[cfg(test)]\ntext(\"in a test\")";
        let found: Vec<String> = hard_coded(src).into_iter().map(|(_, s)| s).collect();
        assert_eq!(found, ["Open a PDF", "Add {name}", "Copy", "Encrypt {n}", "Set by macOS"]);
    }

    /// Every word the window shows is a message in en.ftl, so every language can have it.
    #[test]
    fn no_english_is_written_into_the_interface() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut stack = vec![root.clone()];
        let mut found = Vec::new();
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let src = std::fs::read_to_string(&path).unwrap();
                    let shown = path.strip_prefix(&root).unwrap().display().to_string();
                    found.extend(hard_coded(&src).into_iter().map(|(n, s)| format!("{shown}:{n}: {s:?}")));
                }
            }
        }
        found.sort();
        assert!(found.is_empty(), "English written into the interface; add it to crates/i18n/locales/en.ftl and use reader_i18n::t:\n{}", found.join("\n"));
    }
}
