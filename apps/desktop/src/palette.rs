//! The command palette (⇧⌘P or ⌘K; ⋯ ▸ All commands…): every command in the one table
//! (`menu::entries`) that can run now, with where it lives and its shortcut, filtered as the
//! query is typed. ↑ and ↓ move, Return runs, Esc or the shortcut again closes it. Nothing is
//! built until it opens. It's how every command is reached where there's no menu bar.

use crate::app::App;
use crate::menu::{self, Entry};
use reader_i18n::t;
use rune::{El, Key, KeyEvent, TextEdit, Tx, col, el, icon, row, text, text_input};
use rune_kit::Kit;
use rune_theme_opencode::icons as ic;

#[derive(Default)]
pub struct Palette {
    pub open: bool,
    query: TextEdit,
    /// The highlighted row, in the filtered list.
    at: usize,
}

/// All commands…, its shortcut and ⌘K: opens the palette, or closes it.
pub fn open(s: &mut App, tx: &mut Tx) {
    if s.palette.open {
        return close(s);
    }
    s.custom.menu = None;
    s.palette = Palette { open: true, ..Default::default() };
    tx.focus_when_shown("palette-input", false);
}

fn close(s: &mut App) {
    s.palette.open = false;
}

/// How well `query` matches `name` (both lowercase), if at all: a substring best (at a word's
/// start better still), else the query's letters in order where each starts a word or follows the
/// last one ("ap" for Apply redactions, "rlf" for Rotate left), so a scatter of letters across
/// unrelated words doesn't match.
fn score(query: &str, name: &str) -> Option<i32> {
    if let Some(at) = name.find(query) {
        let word = at == 0 || !name[..at].ends_with(char::is_alphanumeric);
        return Some(1000 - at as i32 + if word { 200 } else { 0 });
    }
    let mut q = query.chars().filter(|c| !c.is_whitespace()).peekable();
    let (mut score, mut last, mut prev) = (0, None::<usize>, ' ');
    for (i, c) in name.chars().enumerate() {
        let start = !prev.is_alphanumeric();
        let next = last == Some(i.wrapping_sub(1));
        if q.peek() == Some(&c) && (start || next) {
            q.next();
            score += if next { 12 } else { 8 };
            last = Some(i);
        }
        prev = c;
    }
    q.peek().is_none().then_some(score - name.len() as i32)
}

/// The commands the query lists, best first (in the table's order with no query).
fn listed(s: &App) -> Vec<&'static Entry> {
    let q = s.palette.query.text.trim().to_lowercase();
    let all = menu::entries().iter().filter(|e| e.is_command() && e.id() != "all-commands" && e.is_enabled(s));
    if q.is_empty() {
        return all.collect();
    }
    // Its name, or its title as the menu has it ("Toggle split view" for Split view).
    let best = |e: &Entry| [e.name(), e.title().trim_end_matches('…')].iter().filter_map(|n| score(&q, &n.to_lowercase())).max();
    let mut hits: Vec<(i32, &'static Entry)> = all.filter_map(|e| best(e).map(|n| (n, e))).collect();
    hits.sort_by_key(|h| -h.0);
    hits.into_iter().map(|h| h.1).collect()
}

fn run(s: &mut App, e: &'static Entry, tx: &mut Tx) {
    close(s);
    e.run(s, tx);
}

fn key(s: &mut App, e: &KeyEvent, tx: &mut Tx) -> bool {
    if crate::shortcuts::is("all-commands", e) || crate::shortcuts::palette_alias().is_some_and(|sc| crate::shortcuts::matches(&sc, e)) {
        close(s);
        return true;
    }
    let list = listed(s);
    let n = list.len();
    let at = s.palette.at.min(n.saturating_sub(1));
    let to = match e.key {
        Key::Escape => {
            close(s);
            return true;
        }
        Key::Enter => {
            if let Some(cmd) = list.get(at) {
                run(s, cmd, tx);
            }
            return true;
        }
        Key::Down if n > 0 => (at + 1) % n,
        Key::Up if n > 0 => (at + n - 1) % n,
        _ => return false,
    };
    s.palette.at = to;
    tx.scroll_into_view(format!("cmd-{}", list[to].id()));
    true
}

/// The palette over the window, while it's open: the query, then the commands. `window`: the
/// window's size, once laid out; a small window gets a narrower, shorter palette.
pub fn layer(s: &App, k: &Kit, window: Option<[f32; 2]>, layer: &mut Vec<El>) {
    if !s.palette.open {
        return;
    }
    let c = &k.c;
    let list = listed(s);
    // The shortcuts in one column, as wide as the longest listed (so the places line up too).
    let keys_w = list.iter().map(|e| crate::shortcuts::label(e.id()).chars().count()).max().map_or(40.0, |n| (n as f32 * 6.5).clamp(40.0, 120.0));
    let [_, win_h] = window.unwrap_or([0.0, 0.0]);
    let top = if win_h > 0.0 && win_h < 520.0 { 16.0 } else { 64.0 };
    // The list as tall as fits under the field, up to its 352.
    let list_h = if win_h > 0.0 { (win_h - top - 16.0 - 48.0).clamp(96.0, 352.0) } else { 352.0 };
    let at = s.palette.at.min(list.len().saturating_sub(1));
    let name = t::all_commands().trim_end_matches('…').trim_end().to_string();
    // An input's 13 on a 16 line, as tall as its line: the row centres it, the glyph, the
    // placeholder, the text and the caret on one line (a taller box drew its line at the top).
    let input = text_input(&s.palette.query, k.ty.ui_compact)
        .key("palette-input")
        .single_line()
        .label(name.clone())
        // The highlighted row, as a screen reader hears it while focus stays in the field.
        .active_descendant(list.get(at).map_or(String::new(), |e| format!("cmd-{}", e.id())))
        .placeholder(t::search_commands().to_string(), c.text_faint)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .color(c.text_base)
        .caret(c.text_base, k.selection())
        .on_edit(|s: &mut App| &mut s.palette.query)
        .on_input_change(|s: &mut App, _tx: &mut Tx| s.palette.at = 0)
        .on_input_key(key);
    let rows = list.iter().enumerate().map(|(i, &e)| {
        let keys = crate::shortcuts::label(e.id());
        let glyph = e.tool.map_or_else(|| el().size(16.0, 16.0), |(_, g)| icon(g, 16.0).color(c.icon_base));
        let r = row()
            .key(format!("cmd-{}", e.id()))
            .role("option")
            .label(e.name().to_string())
            .w_full()
            .h(32.0)
            .px(10.0)
            .gap(10.0)
            .center_y()
            .radius(k.radius.md)
            .child(glyph)
            .child(text(e.name().to_string()).font(k.ty.ui).color(c.text_base).truncate().grow(1.0).shrink().min_w(0.0))
            .child(text(e.group().to_string()).font(k.ty.small).color(c.text_faint))
            .child(text(keys).font(k.ty.small.features(crate::chrome::TNUM)).color(c.text_muted).w(keys_w).align(rune::Align::End))
            .on_press_tx(move |s: &mut App, tx: &mut Tx| run(s, e, tx));
        let r = if i == at { r.fill(c.pressed).focus_selected(true) } else { r };
        k.interactive(r)
    });
    let body = if list.is_empty() {
        col().child(text(t::no_commands()).font(k.ty.ui).color(c.text_faint).py(20.0).w_full().align(rune::Align::Center))
    } else {
        col().key("palette-list").role("listbox").w_full().max_h(list_h).px(6.0).pt(4.0).pb(6.0).scroll(rune::ScrollSpec::default()).children(rows)
    };
    let card = col()
        .key("palette")
        .role("dialog")
        .label(name)
        .w_full()
        .max_w(600.0)
        .radius(12.0)
        .fill(c.bg_base)
        .border(1.0, c.border_base)
        .clip_rounded(12.0)
        // Modal: the window behind it inert and hidden from a screen reader, a press outside or Esc
        // closes it, and focus goes back where it was (it fell to the window's last control).
        .modal(true, close)
        // OpenCode's palette (`switcher-search`): a 28 pt field 6 in from the card, the glyph 6 in
        // and 6 from the text, a hairline 6 under it and 2 over the list (whose rows start 4 lower).
        .child(col().key("palette-search").w_full().pt(6.0).px(6.0).child(row().key("palette-field").h(28.0).px(6.0).gap(6.0).center_y().child(icon(&ic::MAGNIFYING_GLASS, 16.0).color(c.icon_muted)).child(input)))
        .child(rune::hairline(c.border_muted).w_full().mt(6.0).mb(2.0))
        .child(body);
    let backdrop = col().key("palette-backdrop").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).items_center().pt(top).px(16.0).child(k.elevate(card, &k.elevation.floating));
    layer.push(backdrop);
}
