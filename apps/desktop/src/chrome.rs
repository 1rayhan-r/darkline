//! Tabs, the toolbar and the outline sidebar: quiet, small, out of the way.

use rune_kit::shell::{TabItem, TabItemStatus, TabOrientation, TabStrip, TabWords, WindowTitlebar};
use crate::app::App;
use crate::keys::{shortcut, shortcut_alt};
use crate::tab::Fit;
use rune::tok::{self, type_};
use rune::{El, GrowthSpec, Key, KeyEvent, ScrollSpec, Tx, col, el, row, text, text_input};

/// Heights of the tab bar and toolbar together, and the outline sidebar's width.
pub const CHROME_H: f32 = TITLEBAR_H + TOOLBAR_H;
const TOOLBAR_H: f32 = 34.0;
pub const SIDEBAR_W: f32 = 260.0;

fn button(key: &'static str, label: &str, t: &tok::Theme, help: &str) -> El {
    button_with(key, text(label.to_string()).font(type_::LABEL).color(t.text_secondary), t, help)
}

fn button_with(key: &'static str, content: El, t: &tok::Theme, help: &str) -> El {
    el().key(key).role("button").label(help.to_string()).help(help.to_string()).h(24.0).px(8.0).radius(6.0).center().hover(t.hover).child(content)
}

/// A mode button that shows when its mode is on.
fn toggle(key: &'static str, label: &str, on: bool, t: &tok::Theme, help: &str) -> El {
    let b = button(key, label, t, help);
    if on { b.fill(t.hover) } else { b }
}

/// The outline button's three bars. Drawn rather than a ☰: a glyph outside Rune's embedded font
/// makes Rune load the system's fallback fonts before the first frame (12 ms on Linux).
fn bars(t: &tok::Theme) -> El {
    let bar = || el().w(14.0).h(1.5).radius(1.0).fill(t.text_secondary);
    col().gap(3.0).child(bar()).child(bar()).child(bar())
}

/// The titlebar the window declares (`App::titlebar`), as OpenCode (Rune) does for top tabs:
/// on macOS a 36 pt band with 28 pt controls 8 pt down and the traffic lights centred on them,
/// 14 pt in; on Windows, and on Linux where Rune draws the frame, a 44 pt row with the caption
/// buttons at its end (nothing on Linux under a native frame).
pub const TITLEBAR_H: f32 = if cfg!(target_os = "macos") { 36.0 } else { 44.0 };
const TOP_ROW_PAD: f32 = 8.0;
pub const TRAFFIC_LIGHTS: (f32, f32) = (14.0, TOP_ROW_PAD + 14.0 - 7.0);
/// The width kept for the traffic lights before the first tab (`macTrafficLightsBaseWidth`).
const LIGHTS_W: f32 = 74.0;
/// The tab strip's key; its width at the last layout is what the tabs share.
pub const STRIP: &str = "tabs-strip";

/// The `+` after the last tab.
static PLUS: rune::Icon = rune::Icon { name: "plus", view: 16.0, body: r#"<path d="M8 3.5v9M3.5 8h9" stroke="currentColor" stroke-linecap="round"/>"# };

/// The width at which `tabs` tabs at their full 224 pt, their gaps and the `+` all fit: from
/// there up the strip's width changes nothing, so the view needn't read it.
pub fn full_strip_w(tabs: usize) -> f32 {
    tabs as f32 * (224.0 + 8.0) + 96.0
}

/// The tabs in the window's titlebar, built as OpenCode (Rune)'s are: rune-kit's
/// `WindowTitlebar` keeps them clear of the window's own controls (`Cx::chrome_insets`: the
/// traffic lights on macOS, none in full screen; Rune's caption buttons on Windows and frameless
/// Wayland), and empty space moves the window (a double click zooms it per the system setting);
/// its `TabStrip` shares `strip_w` between the tabs, then scrolls, reorders by drag and closes
/// with a middle click.
pub fn tab_bar(s: &App, t: &tok::Theme, insets: rune::ChromeInsets, dark: bool, strip_w: Option<f32>) -> El {
    let kit = rune_kit::Kit::neutral(dark);
    // Rune draws the window's caption buttons in this row (Windows, frameless Linux).
    let caption_row = cfg!(target_os = "windows") || (cfg!(target_os = "linux") && insets.height > 0.0);
    let (row_pad, leading_pad) = match () {
        _ if caption_row => (0.0, 14.0),
        // `WindowTitlebar` keeps the lights' own width clear; 74 and 10 more from the edge.
        _ if insets.leading > 0.0 => (TOP_ROW_PAD, (LIGHTS_W - insets.leading).max(0.0) + 10.0),
        // macOS in full screen: the band keeps its height, the lights are gone.
        _ if cfg!(target_os = "macos") => (TOP_ROW_PAD, 8.0),
        // Under a native frame (X11, KDE) the tabs sit centred in the band.
        _ => (0.0, 8.0),
    };
    // The same height under every frame, so the view below starts where `CHROME_H` says.
    let row_h = TITLEBAR_H;
    let ids: Vec<String> = s.tabs.iter().map(|t| t.id.to_string()).collect();
    let active = s.tabs.get(s.active).map(|t| t.id.to_string());
    let items = s.tabs.iter().zip(&ids).map(|(tab, id)| {
        let status = match (&tab.doc, &tab.error) {
            (_, Some(_)) => Some(TabItemStatus::Failed),
            (None, None) => Some(TabItemStatus::Busy),
            _ => None,
        };
        TabItem::new(id.as_str(), tab.title.as_str()).icon(&rune_kit::glyphs::FILE_TEXT).status(status)
    });
    let new_tab = row()
        .key("new-tab")
        .role("button")
        .label(format!("Open a PDF ({})", shortcut("T")))
        .help(format!("Open a PDF ({})", shortcut("T")))
        .size(28.0, 28.0)
        .radius(6.0)
        .center()
        .hover(t.hover)
        .on_press_tx(|_: &mut App, tx: &mut Tx| crate::keys::open_dialog(tx))
        .child(rune::icon(&PLUS, 16.0).color(t.text_secondary));
    let words = TabWords { busy: "Opening", failed: "Couldn't open", ..TabWords::default() };
    let strip = TabStrip::new(STRIP, TabOrientation::Horizontal)
        .tabs(items)
        .active(active.as_deref())
        .viewport_width(strip_w)
        .fill(t.card)
        .label("Tabs")
        .words(words)
        .trailing_action(new_tab)
        .drag_state(&s.tab_drag, |s: &mut App| &mut s.tab_drag)
        .on_select(|s: &mut App, id, _| {
            if let Some(i) = s.tabs.iter().position(|t| t.id.to_string() == id) {
                s.activate(i);
            }
        })
        .on_close(|s: &mut App, id, _| {
            if let Ok(id) = id.parse() {
                s.close_tab_id(id);
            }
        })
        .on_reorder(|s: &mut App, r, _| s.move_tab(r.from, r.to))
        .build(&kit);
    WindowTitlebar::from_insets(insets)
        .key("tabs")
        .height(row_h)
        .top_padding(row_pad)
        .leading_padding(leading_pad)
        .fill(t.card)
        .tabs(strip)
        .build(&kit)
}

fn field(key: &'static str, edit: &rune::TextEdit, placeholder: &str, w: f32, t: &tok::Theme) -> El {
    text_input(edit, type_::LABEL)
        .key(key)
        .single_line()
        .placeholder(placeholder.to_string(), t.text_secondary)
        .w(w)
        .h(24.0)
        .px(8.0)
        .radius(6.0)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .color(t.text)
}

pub fn toolbar(s: &App, t: &tok::Theme) -> El {
    let mut left = row().gap(6.0).items_center();
    let mut right = row().gap(2.0).items_center();
    if let Some(tab) = s.tab()
        && tab.doc.is_some()
    {
        if !tab.outline.is_empty() {
            left = left.child(button_with("sidebar", bars(t), t, "Outline").on_press(|s: &mut App| {
                s.sidebar = !s.sidebar;
                s.mark_dirty();
            }));
        }
        let n = tab.layout.len();
        let cur = tab.vis.current + 1;
        if s.goto_open {
            left = left.child(
                field("goto", &s.goto_edit, &format!("1–{n}"), 64.0, t)
                    .on_edit(|s: &mut App| &mut s.goto_edit)
                    .on_input_key(|s: &mut App, e: &KeyEvent, _tx: &mut Tx| match e.key {
                        Key::Enter => {
                            if let Ok(p) = s.goto_edit.text.trim().parse::<usize>()
                                && p >= 1
                            {
                                s.go_to_page(p - 1, None);
                            }
                            s.goto_open = false;
                            true
                        }
                        Key::Escape => {
                            s.goto_open = false;
                            true
                        }
                        _ => false,
                    }),
            );
            left = left.child(text(format!("of {n}")).font(type_::LABEL).color(t.text_secondary));
        } else {
            left = left.child(
                button("page", &format!("{cur} / {n}"), t, &format!("Go to page ({})", shortcut_alt("G"))).on_press_tx(|s: &mut App, tx: &mut Tx| crate::keys::open_goto(s, tx)),
            );
        }
        if s.search_open {
            let found = &tab.search;
            let status = match (found.total(), found.position(), found.done) {
                _ if found.error.is_some() => "Invalid pattern".to_string(),
                (0, _, true) if !found.query.trim().is_empty() => "No matches".to_string(),
                (0, _, _) => String::new(),
                (n, Some(c), done) => format!("{} of {n}{}", c + 1, if done { "" } else { "+" }),
                (n, None, _) => format!("{n}"),
            };
            right = right
                .child(text(status).font(type_::LABEL).color(t.text_secondary))
                .child(
                    field("search", &s.search_edit, "Find", 200.0, t)
                        .on_edit(|s: &mut App| &mut s.search_edit)
                        .on_input_change(|s: &mut App, _tx: &mut Tx| {
                            let q = s.search_edit.text.clone();
                            s.start_search(q);
                        })
                        .on_input_key(|s: &mut App, e: &KeyEvent, _tx: &mut Tx| match e.key {
                            Key::Enter => {
                                s.next_hit(!e.mods.shift);
                                true
                            }
                            Key::Escape => {
                                crate::keys::close_search(s);
                                true
                            }
                            _ => false,
                        }),
                )
                .child(el().w(8.0));
        }
        let pct = format!("{:.0}%", tab.zoom() * 100.0);
        right = right
            .child(button("zoom-out", "−", t, &format!("Zoom out ({})", shortcut("−"))).on_press(|s: &mut App| s.zoom_step(false)))
            .child(button("zoom", &pct, t, "Actual size").on_press(|s: &mut App| s.set_zoom(1.0, None)))
            .child(button("zoom-in", "+", t, &format!("Zoom in ({})", shortcut("+"))).on_press(|s: &mut App| s.zoom_step(true)))
            .child(toggle("fit-width", "Width", tab.fit == Fit::Width, t, &format!("Fit width ({})", shortcut("0"))).on_press(|s: &mut App| s.fit(Fit::Width)))
            .child(toggle("fit-page", "Page", tab.fit == Fit::Page, t, &format!("Fit page ({})", shortcut_alt("0"))).on_press(|s: &mut App| s.fit(Fit::Page)))
            .child(button("find", "Find", t, &format!("Find ({})", shortcut("F"))).on_press_tx(|s: &mut App, tx: &mut Tx| crate::keys::open_search(s, tx)));
    }
    // Empty space under the tabs moves the window too, as OpenCode (Rune)'s drag inset does; the
    // buttons and fields keep their presses.
    row().key("toolbar").window_drag().w_full().h(TOOLBAR_H).px(10.0).items_center().justify_between().fill(t.card).child(left).child(right)
}

pub fn sidebar(s: &App, t: &tok::Theme, dark: bool) -> Option<El> {
    let tab = s.tab()?;
    if !s.sidebar || tab.outline.is_empty() {
        return None;
    }
    let n = tab.outline.len();
    let current = tab.vis.current;
    let rows = col().key("outline-rows").w_full().growth(GrowthSpec::default()).virtual_rows(
        n,
        26.0,
        |_: &App, i| format!("o{i}").into(),
        move |s: &App, i| {
            let Some(tab) = s.tab() else { return el() };
            let Some(item) = tab.outline.get(i) else { return el() };
            let t = tok::theme(dark);
            let (page, top) = (item.page, item.top);
            let here = page == Some(current);
            row()
                .key(format!("o{i}"))
                .w_full()
                .h(26.0)
                .pl(10.0 + item.depth as f32 * 14.0)
                .pr(10.0)
                .gap(8.0)
                .items_center()
                .justify_between()
                .hover(t.hover)
                .on_press(move |s: &mut App| {
                    if let Some(p) = page {
                        s.go_to_page(p, top);
                    }
                })
                .child(text(item.title.clone()).font(type_::LABEL).color(if here { t.text } else { t.text_secondary }).truncate())
                .child(text(page.map(|p| (p + 1).to_string()).unwrap_or_default()).font(type_::LABEL).color(t.text_secondary))
        },
    );
    Some(
        col()
            .key("sidebar")
            .w(SIDEBAR_W)
            .h_full()
            .fill(t.card)
            .border(0.0, t.card_border)
            .child(el().h(6.0))
            .child(col().key("outline").w_full().grow(1.0).scroll(ScrollSpec::default()).child(rows)),
    )
}