//! The interface's words in every language the app ships, for the desktop app and the mobile
//! apps alike (no UI dependency). The CLI and the logs stay English: the CLI is a stable contract
//! for scripts and agents, and logs are read by us.
//!
//! The build compiles `locales/<tag>.ftl` (Fluent) into one text blob per language and the end
//! of each message in it. A message is a function in [`t`], checked at compile time; calling it
//! slices the current language's blob: nothing is parsed, hashed or allocated, and nothing runs
//! at launch. Switching language ([`Language::set`]) swaps one index, and the next lookup speaks
//! the new language. Messages with variables fill them into one `String`, as `format!` would.
//!
//! Also here: CLDR plural rules for these languages, the decimal separator and the clock
//! ([`decimal`], [`time`]), and the system's preferred languages ([`system_languages`]) matched
//! to the ones we have ([`pick`]).

mod plural;
mod system;

use core::fmt::{Display, Write as _};
pub use system::system_languages;

include!(concat!(env!("OUT_DIR"), "/strings.rs"));

/// One language's table and formats (generated in `LANGS`; English first).
struct Lang {
    tag: &'static str,
    rtl: bool,
    text: &'static str,
    /// Where each slot (a message, or a plural form) ends in `text`; it starts where the
    /// previous one ends.
    ends: &'static [u32; SLOTS],
    rule: plural::Rule,
    decimal: char,
    clock: Clock,
}

/// How the time of day reads (CLDR's short time).
enum Clock {
    /// `14:32`, `9:05` without `pad`, `14.32` in Indonesian.
    H24 { pad: bool, sep: char },
    /// `2:32 PM`, `오후 2:32` (the period `before`), `下午2:32` (without a `space`).
    H12 { am: &'static str, pm: &'static str, before: bool, space: bool },
}

impl Lang {
    #[inline]
    fn slot(&self, i: usize) -> &'static str {
        let start = i.checked_sub(1).map_or(0, |j| self.ends[j] as usize);
        &self.text[start..self.ends[i] as usize]
    }

    fn plural(&self, base: usize, n: u64) -> &'static str {
        self.slot(base + self.rule.category(n))
    }
}

#[cfg(not(any(test, feature = "per-thread")))]
static CURRENT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(any(test, feature = "per-thread"))]
thread_local! {
    static CURRENT: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

#[inline]
fn current() -> usize {
    #[cfg(not(any(test, feature = "per-thread")))]
    return CURRENT.load(std::sync::atomic::Ordering::Relaxed);
    #[cfg(any(test, feature = "per-thread"))]
    return CURRENT.with(|c| c.get());
}

#[inline]
fn lang() -> &'static Lang {
    &LANGS[current()]
}

/// A message's text in the current language (the functions in [`t`] call this). One call, not
/// inlined: the slice's bounds checks at each of the app's call sites came to 60 KB of code.
#[doc(hidden)]
#[inline(never)]
pub fn text(slot: usize) -> &'static str {
    lang().slot(slot)
}

/// The plural form for `n` of the message whose forms start at `base`.
#[doc(hidden)]
#[inline(never)]
pub fn plural(base: usize, n: u64) -> &'static str {
    lang().plural(base, n)
}

/// A template with its variables filled in, in the order [`t`]'s function takes them.
#[doc(hidden)]
pub fn fill(template: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(template.len() + 8 * args.len());
    let mut rest = template;
    while let Some(i) = rest.bytes().position(|b| (0x10..0x20).contains(&b)) {
        out.push_str(&rest[..i]);
        if let Some(arg) = args.get(usize::from(rest.as_bytes()[i] - 0x10)) {
            let _ = write!(out, "{arg}");
        }
        rest = &rest[i + 1..];
    }
    out.push_str(rest);
    out
}

/// A message without variables, as a value (`msg::OPEN`): its words in the current language, or
/// its English, which doesn't change with the language (for ids made from it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Msg(u16);

impl Msg {
    /// No words: a menu's separator.
    pub const EMPTY: Msg = Msg(u16::MAX);

    #[inline]
    pub fn text(self) -> &'static str {
        if self == Msg::EMPTY { "" } else { text(self.0 as usize) }
    }

    pub fn english(self) -> &'static str {
        if self == Msg::EMPTY { "" } else { LANGS[0].slot(self.0 as usize) }
    }
}

/// One of the languages the app speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Language(u8);

impl Language {
    /// The source language, and the one used when nothing the system asks for is here.
    pub const ENGLISH: Language = Language(0);

    /// Every language, English first, then by its own name.
    pub fn all() -> impl ExactSizeIterator<Item = Language> {
        (0..LANGS.len() as u8).map(Language)
    }

    /// The language in use now.
    pub fn current() -> Language {
        Language(current() as u8)
    }

    /// Makes this the language every later lookup speaks; returns whether it changed.
    pub fn set(self) -> bool {
        #[cfg(not(any(test, feature = "per-thread")))]
        return CURRENT.swap(self.0 as usize, std::sync::atomic::Ordering::Relaxed) != self.0 as usize;
        #[cfg(any(test, feature = "per-thread"))]
        return CURRENT.with(|c| c.replace(self.0 as usize)) != self.0 as usize;
    }

    /// Its BCP 47 tag: `en`, `pt-BR`, `zh-Hant`.
    pub fn tag(self) -> &'static str {
        LANGS[self.0 as usize].tag
    }

    /// Its name in itself (`Deutsch`, `日本語`), as a language picker lists it.
    pub fn name(self) -> &'static str {
        LANGS[self.0 as usize].slot(NAME_SLOT)
    }

    /// Whether it reads right to left.
    pub fn rtl(self) -> bool {
        LANGS[self.0 as usize].rtl
    }

    /// The language whose tag is `tag` (letter case aside).
    pub fn from_tag(tag: &str) -> Option<Language> {
        LANGS.iter().position(|l| l.tag.eq_ignore_ascii_case(tag)).map(|i| Language(i as u8))
    }
}

/// The first of `preferred` (BCP 47 tags or POSIX locale names, most wanted first) that one of
/// ours matches, else English. A tag matches by its language, with its script or region telling
/// Traditional Chinese (`zh-Hant`, `zh-TW`, `zh-HK`, `zh-MO`) from Simplified; `pt` anywhere
/// takes Brazilian Portuguese, `en-GB` English. So `zh-Hant-TW` falls back to `zh-Hant`, then to
/// the next preferred language, then to English.
pub fn pick<'a>(preferred: impl IntoIterator<Item = &'a str>) -> Language {
    preferred.into_iter().find_map(matching).unwrap_or(Language::ENGLISH)
}

fn matching(tag: &str) -> Option<Language> {
    // `de_AT.UTF-8@euro` is `de-AT`.
    let tag = tag.split(['.', '@']).next()?;
    let mut parts = tag.split(['-', '_']);
    let language = parts.next()?.to_ascii_lowercase();
    if language.is_empty() || language == "c" || language == "posix" {
        return None;
    }
    let rest: Vec<String> = parts.map(str::to_ascii_lowercase).collect();
    let script = rest.iter().find(|p| p.len() == 4).map(String::as_str);
    let region = rest.iter().find(|p| p.len() == 2 || p.len() == 3 && p.bytes().all(|b| b.is_ascii_digit())).map(String::as_str);
    let want = match language.as_str() {
        "zh" if script == Some("hant") || script.is_none() && matches!(region, Some("tw" | "hk" | "mo")) => "zh-Hant",
        "zh" => "zh-Hans",
        "pt" => "pt-BR",
        // Java's old code for Indonesian, which Android still reports.
        "in" => "id",
        other => other,
    };
    Language::from_tag(want).or_else(|| (want != language).then(|| Language::from_tag(&language)).flatten())
}

/// `value` with `digits` decimals and the current language's separator: `1.5`, `1,5`.
pub fn decimal(value: f64, digits: usize) -> String {
    decimal_in(lang(), value, digits)
}

fn decimal_in(l: &Lang, value: f64, digits: usize) -> String {
    let s = format!("{value:.digits$}");
    if l.decimal == '.' { s } else { s.replace('.', l.decimal.encode_utf8(&mut [0; 4])) }
}

/// The time of day as the current language's clock shows it: `2:32 PM`, `14:32`, `오후 2:32`.
pub fn time(hour: u32, minute: u32) -> String {
    time_in(lang(), hour, minute)
}

fn time_in(l: &Lang, hour: u32, minute: u32) -> String {
    match l.clock {
        Clock::H24 { pad: true, sep } => format!("{hour:02}{sep}{minute:02}"),
        Clock::H24 { pad: false, sep } => format!("{hour}{sep}{minute:02}"),
        Clock::H12 { am, pm, before, space } => {
            let h = if hour.is_multiple_of(12) { 12 } else { hour % 12 };
            let period = if hour < 12 { am } else { pm };
            let gap = if space { " " } else { "" };
            if before { format!("{period}{gap}{h}:{minute:02}") } else { format!("{h}:{minute:02}{gap}{period}") }
        }
    }
}

#[cfg(test)]
mod tests;
