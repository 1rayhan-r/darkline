//! Tabs, the toolbar and the outline sidebar: quiet, small, out of the way.

use rune_kit::shell::{TabItem, TabItemStatus, TabOrientation, TabStrip, WindowTitlebar};
use crate::app::App;
use crate::keys::{shortcut, shortcut_alt};
use crate::tab::Fit;
use rune::tok::{self, type_};
use rune::{El, GrowthSpec, Key, KeyEvent, ScrollSpec, Tx, col, el, row, text, text_input};

/// Heights of the tab bar and toolbar together, and the outline sidebar's width.
pub const CHROME_H: f32 = 70.0;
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

/// The titlebar band's height (`App::titlebar`): the tab row.
pub const TABS_H: f32 = 36.0;
/// A tab's height, centred in the band like the window's controls (rune-kit's own default). A
/// tab as tall as the band ran into the window's top edge.
const TAB_H: f32 = 28.0;
/// The tab strip's key.
pub const STRIP: &str = "tabs-strip";
/// macOS: the close button's top-left, so the 14 pt traffic lights sit centred on the tab row
/// (AppKit's own spot, 7 × 6, is above its middle).
pub const TRAFFIC_LIGHTS: (f32, f32) = (12.0, (TABS_H - 14.0) / 2.0);

/// The tabs in the window's titlebar: rune-kit's `WindowTitlebar` keeps them clear of the
/// window's own controls (`Cx::chrome_insets`: the traffic lights on macOS, none in full screen;
/// the caption buttons Rune draws on Windows and frameless Wayland) and makes empty space move
/// the window (a double click zooms it per the system setting); its `TabStrip` shrinks tabs then
/// scrolls them, reorders them by drag and closes them with a middle click.
/// `strip_w` is the strip's width from the last layout (`STRIP` in `Cx::layout_size`): without it
/// the tabs keep their widest and scroll instead of shrinking first.
pub fn tab_bar(s: &App, t: &tok::Theme, insets: rune::ChromeInsets, strip_w: Option<f32>, dark: bool) -> El {
    let kit = rune_kit::Kit::neutral(dark);
    let ids: Vec<String> = s.tabs.iter().map(|t| t.id.to_string()).collect();
    let active = s.tabs.get(s.active).map(|t| t.id.to_string());
    let items = s.tabs.iter().zip(&ids).map(|(tab, id)| {
        let busy = tab.doc.is_none() && tab.error.is_none();
        TabItem::new(id.as_str(), tab.title.as_str()).icon(&rune_kit::glyphs::FILE_TEXT).status(busy.then_some(TabItemStatus::Busy))
    });
    let new_tab = button("new-tab", "+", t, &format!("Open a PDF ({})", shortcut("T"))).on_press_tx(|_: &mut App, tx: &mut Tx| crate::keys::open_dialog(tx));
    let strip = TabStrip::new(STRIP, TabOrientation::Horizontal)
        .tabs(items)
        .active(active.as_deref())
        .viewport_width(strip_w)
        .fill(t.card)
        .row_height(TAB_H)
        .label("Tabs")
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
    // 36 pt everywhere: under a native frame (X11, KDE) the insets have no height and the band
    // would fall back to rune-kit's 44, off from `CHROME_H`.
    WindowTitlebar::from_insets(insets).key("tabs").height(TABS_H).fill(t.card).tabs(strip).build(&kit)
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
            let status = match (found.hits.len(), found.current, found.done) {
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
    row().key("toolbar").w_full().h(34.0).px(10.0).items_center().justify_between().fill(t.card).child(left).child(right)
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