//! What the person sees of agents: the strip over the pages while one works (Stop, then Resume or
//! Undo its changes), the outlines it points at, the Agents section of Settings (OpenCode, other
//! apps), and the offer to connect OpenCode.

use super::opencode::Status;
use crate::app::App;
use reader_i18n::t;
use rune::{El, Transition, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, Switch, Toast};

/// The strip: floating over the top of the pages (a row would lay the pages out again each time
/// an agent starts and stops), whole on its first frame.
pub fn strip(s: &App, k: &Kit) -> Option<El> {
    let w = s.agents.working.as_ref()?;
    let stopped = s.agents.stopped.contains(&w.session);
    let doc = s.tabs.iter().find(|t| t.id == w.tab).map_or_else(String::new, |t| t.title.clone());
    let agent = w.session.name();
    let c = &k.c;
    let mut bar = row().key("agent-strip").h(36.0).pl(12.0).pr(4.0).gap(8.0).center_y().radius(8.0).fill(c.bg_base).max_w(640.0);
    if stopped {
        bar = bar
            .child(text(t::agents_stopped(&agent)).font(k.ty.ui).color(c.text_muted).shrink().truncate())
            .child(Button::new(t::agents_undo_changes()).variant(ButtonVariant::Ghost).control_size(ControlSize::Regular).on_press(super::undo_stopped).build(k).key("agent-undo"))
            .child(Button::new(t::agents_resume()).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(super::resume).build(k).key("agent-resume"));
    } else {
        bar = bar
            .child(el().size(8.0, 8.0).radius(4.0).fill(c.text_base))
            .child(text(t::agents_working(&agent, &doc)).font(k.ty.ui_medium).color(c.text_base).shrink().truncate())
            .children(w.message.as_ref().map(|m| row().gap(8.0).center_y().shrink().min_w(0.0).child(el().size(3.0, 3.0).radius(1.5).fill(c.text_faint)).child(text(m.clone()).font(k.ty.ui).color(c.text_muted).shrink().truncate())))
            .child(Button::new(t::agents_stop()).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(super::stop).build(k).key("agent-stop"));
    }
    let bar = k.elevate(bar, &k.elevation.floating);
    let top = crate::chrome::TITLEBAR_H + crate::chrome::TOOLBAR_H + 10.0;
    Some(row().key("agent-strip-place").w_full().justify_center().pin(Some(0.0), Some(top), Some(0.0), None).child(bar).transition(Transition::asymmetric(Transition::none(), Transition::opacity())))
}

/// The outlines an agent points at on page `i` (at zoom `z`), in the text colour: not saved.
pub fn pointers(s: &App, i: usize, z: f32, k: &Kit, mut e: El) -> El {
    let Some(tab) = s.tab() else { return e };
    let Some((doc, page, rects)) = &s.agents.pointers else { return e };
    if *doc != tab.id || *page != i {
        return e;
    }
    // Paper is light in both appearances.
    let ink = crate::chrome::kit(false).c.text_base;
    for (n, r) in rects.iter().enumerate() {
        let (x0, y0, x1, y1) = (r[0].min(r[2]), r[1].min(r[3]), r[0].max(r[2]), r[1].max(r[3]));
        e = e.child(el().key(format!("agent-pointer-{n}")).absolute(x0 * z - 3.0, y0 * z - 3.0).size((x1 - x0) * z + 6.0, (y1 - y0) * z + 6.0).radius(3.0).border(2.0, ink).fill(rune::Color { a: 0.06, ..k.c.text_base }));
    }
    e
}

/// A button's words and what it does.
type Action = (String, fn(&mut App, &mut Tx));

/// Settings' Agents section: its own block, so it can become a page of its own.
pub fn settings(s: &App, k: &Kit) -> El {
    let c = &k.c;
    let small = |words: String| text(words).font(k.ty.small).color(c.text_faint).wrap().w_full();
    let beta = row().gap(6.0).center_y().child(text(t::agents_opencode().to_string()).font(k.ty.ui_medium).color(c.text_strong)).child(text(t::agents_beta().to_string()).font(k.ty.small_medium).color(c.text_faint).px(6.0).radius(4.0).border(1.0, c.border_base));
    let connected = super::pref(super::PREF_OPENCODE);
    let (about, button): (String, Option<Action>) = match super::opencode::status() {
        _ if connected => match super::opencode::status() {
            Status::Connected { .. } => (t::agents_opencode_connected().to_string(), Some((t::agents_disconnect().to_string(), disconnect))),
            Status::TooOld(v) => (t::agents_opencode_too_old(v), Some((t::agents_update_opencode().to_string(), get_opencode))),
            Status::NotOurs => (t::agents_opencode_not_ours().to_string(), Some((t::agents_disconnect().to_string(), disconnect))),
            _ => (t::agents_opencode_not_running().to_string(), Some((t::agents_disconnect().to_string(), disconnect))),
        },
        Status::NotInstalled => (t::agents_opencode_not_installed().to_string(), Some((t::agents_get_opencode().to_string(), get_opencode))),
        Status::TooOld(v) => (t::agents_opencode_too_old(v), Some((t::agents_update_opencode().to_string(), get_opencode))),
        Status::Unknown => (t::agents_opencode_about().to_string(), None),
        _ => (t::agents_opencode_about().to_string(), Some((t::agents_connect().to_string(), connect))),
    };
    let opencode = row()
        .key("set-agents-opencode")
        .w_full()
        .min_h(52.0)
        .py(8.0)
        .gap(16.0)
        .center_y()
        .child(col().gap(2.0).grow(1.0).shrink().min_w(0.0).child(beta).child(small(about)))
        .children(button.map(|(label, f)| Button::new(label).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press_tx(f).build(k).key("agents-opencode-button")));
    let on = super::local::enabled();
    let switch = Switch::new(on).label(t::agents_local_switch(crate::brand::NAME)).hide_label().on_toggle(|_: &mut App| super::set_local(!super::local::enabled())).build(k).key("agents-local-switch");
    let n = super::local::connected();
    let local_about = if on && n > 0 { t::agents_local_connected(n.to_string()) } else { t::agents_local_about(crate::brand::NAME) };
    let local = row()
        .key("set-agents-local")
        .w_full()
        .min_h(52.0)
        .py(8.0)
        .gap(16.0)
        .center_y()
        .child(col().gap(2.0).grow(1.0).shrink().min_w(0.0).child(text(t::agents_local().to_string()).font(k.ty.ui_medium).color(c.text_strong)).child(small(local_about)))
        .child(switch);
    let copy = Button::new(t::agents_copy_setup().to_string())
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Regular)
        .on_press_tx(|_: &mut App, tx: &mut Tx| setup_menu(tx))
        .build(k)
        .key("agents-copy-setup");
    let working = s.agents.working.as_ref().filter(|w| !s.agents.stopped.contains(&w.session)).map(|w| {
        row()
            .key("set-agents-working")
            .w_full()
            .py(6.0)
            .gap(12.0)
            .center_y()
            .child(el().size(8.0, 8.0).radius(4.0).fill(c.text_base))
            .child(text(t::agents_working_now(w.session.name())).font(k.ty.ui).color(c.text_base).grow(1.0).truncate())
            .child(Button::new(t::agents_stop()).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(super::stop).build(k).key("agents-settings-stop"))
    });
    col()
        .key("settings-agents")
        .w_full()
        .child(text(t::agents_section()).font(k.ty.small_medium).color(c.text_faint).pb(4.0).pt(12.0))
        .children(working)
        .child(opencode)
        .child(local)
        .children(on.then(|| row().w_full().pb(8.0).child(copy)))
}

fn connect(_: &mut App, _: &mut Tx) {
    super::set_opencode(true);
}

fn disconnect(_: &mut App, _: &mut Tx) {
    super::set_opencode(false);
}

fn get_opencode(_: &mut App, tx: &mut Tx) {
    let _ = tx.open_url("https://opencode.ai/download");
}

/// Copy setup: the server's entry for each agent app, with this install's command.
fn setup_menu(tx: &mut Tx) {
    let menu = rune::PopupMenu::new()
        .item(rune::PopupItem::new("claude", t::agents_copy_claude()))
        .item(rune::PopupItem::new("cursor", t::agents_copy_cursor()))
        .item(rune::PopupItem::new("codex", t::agents_copy_codex()))
        .item(rune::PopupItem::new("json", t::agents_copy_json()));
    tx.popup_menu(menu, "agents-copy-setup", |_: &mut App, picked, tx: &mut Tx| {
        if let Some(p) = picked {
            tx.copy(setup(p));
        }
    });
}

/// An agent app's entry for this server: Claude Desktop's and Cursor's `mcpServers`, Codex's
/// `mcp_servers` (TOML), or the bare command.
pub fn setup(app: &str) -> String {
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    let name = super::opencode::client_name();
    let entry = serde_json::json!({"command": exe, "args": ["--mcp"]});
    match app {
        "codex" => format!("[mcp_servers.{name}]\ncommand = {}\nargs = [\"--mcp\"]\n", serde_json::Value::String(exe)),
        "json" => serde_json::to_string_pretty(&entry).unwrap_or_default(),
        _ => serde_json::to_string_pretty(&serde_json::json!({"mcpServers": {name: entry}})).unwrap_or_default(),
    }
}

/// The offer to connect OpenCode: bottom right, as the default PDF reader's, when it's its turn.
pub fn offer(s: &App, k: &Kit, window_w: Option<f32>) -> Option<El> {
    if !s.offers.opencode {
        return None;
    }
    let toast = Toast::new("opencode-offer", t::agents_offer_title(crate::brand::NAME))
        .icon(k, &rune_theme_opencode::icons::FILE_DOCUMENT)
        .description(t::agents_offer_about().to_string())
        .action(k, t::agents_connect(), true, |s: &mut App, _: &mut Tx| {
            crate::offers::answer_opencode(s);
            super::set_opencode(true);
        })
        .on_close(|s: &mut App| crate::offers::answer_opencode(s))
        .build(k)
        .transition(Transition::asymmetric(Transition::none(), Transition::opacity()));
    Some(match window_w.filter(|w| *w <= 600.0) {
        Some(w) => toast.w((w - 32.0).max(0.0)).pin(Some(16.0), None, None, Some(16.0)),
        None => toast.pin(None, None, Some(32.0), Some(48.0)),
    })
}
