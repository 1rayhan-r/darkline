//! What the person sees of agents: the pill at the foot of the pages while one works (Stop, then
//! Resume or Undo its changes) and the mark on its document's tab (`chrome::tab_bar`), the outlines
//! it points at, the Agents section of Settings (OpenCode, other apps), and the offer to connect
//! OpenCode.

use super::grid::Pose;
use super::opencode::{Job, Status};
use crate::app::App;
use reader_i18n::t;
use rune::{El, Transition, Tx, col, el, row, text};
use rune_kit::{Badge, Button, ButtonVariant, ControlSize, Kit, Spinner, Switch, Toast};

/// The pill while an agent works: at the foot of the pages with the status pills
/// (`chrome::pills`), so it covers no control and moves nothing. Neutral as they are: an agent at
/// work is nothing to be alarmed by (its edits are undo steps, Stop is always there). Its name, its
/// latest action (or where it works), Stop; quiet a while, the name and Stop; stopped, Undo its
/// changes and Resume. Whole on its first frame (DESIGN.md).
pub fn pill(s: &App, k: &Kit) -> Option<El> {
    let w = s.agents.working.as_ref()?;
    let agent = w.session.name();
    let c = &k.c;
    let button = |words: &str, variant: ButtonVariant, key: &str, f: fn(&mut App)| Button::new(words.to_string()).variant(variant).control_size(ControlSize::Small).on_press(f).build(k).key(key.to_string());
    let words = |w: String, ink: rune::Color| text(w).font(k.ty.small_medium).color(ink).truncate().shrink().min_w(0.0);
    // The grid at Desktop's progress size, in its busy ink (`busy_glyph`); its dots start a point in.
    let mark = super::grid::grid(pose(s, w), s.agents.fading.map(|f| f.0), 16.0, c.icon_base);
    let mut p = row().key("agent-pill").h(28.0).pl(9.0).pr(4.0).gap(6.0).radius(14.0).center_y().fill(c.bg_base).shrink().min_w(0.0).child(mark);
    if s.agents.stopped.contains(&w.session) {
        p = p.child(words(t::agents_stopped(&agent), c.text_muted)).child(button(t::agents_undo_changes(), ButtonVariant::Ghost, "agent-undo", super::undo_stopped)).child(button(t::agents_resume(), ButtonVariant::Neutral, "agent-resume", super::resume));
    } else {
        let message = w.message.clone().filter(|_| !s.agents.idle);
        // Its name, or where it works when that isn't the document in front (or there's nothing
        // more to say).
        let here = s.tab().is_some_and(|t| t.id == w.tab);
        let who = if here && (message.is_some() || s.agents.idle) {
            agent
        } else {
            t::agents_working(&agent, s.tabs.iter().find(|t| t.id == w.tab).map_or("", |t| t.title.as_str()))
        };
        p = p.child(words(who, c.text_base));
        if let Some(m) = message {
            p = p.child(text("·").font(k.ty.small).color(c.text_faint)).child(words(m, c.text_muted));
        }
        p = p.child(button(t::agents_stop(), ButtonVariant::Neutral, "agent-stop", super::stop));
    }
    Some(row().key("agent-pill-place").justify_center().px(12.0).child(k.elevate(p, &k.elevation.floating)))
}

/// What the working agent's grid shows.
pub(super) fn pose(s: &App, w: &super::Working) -> Pose {
    match () {
        _ if s.agents.stopped.contains(&w.session) => Pose::Stopped,
        _ if w.finished => Pose::Finished,
        _ if s.agents.acting => Pose::Acting(w.figure),
        _ => Pose::Waiting,
    }
}

/// Tab `tab`'s mark while an agent works in it, so it's seen from the other tabs: the pill's
/// grid, in phase with it, at the tab ring's size and ink (rune-kit's `busy_ring`).
pub fn tab_mark(s: &App, tab: u64, k: &Kit) -> Option<El> {
    let w = s.agents.working.as_ref().filter(|w| w.tab == tab && !s.agents.stopped.contains(&w.session))?;
    Some(super::grid::grid(pose(s, w), None, 14.0, k.c.icon_base))
}

/// The outlines an agent points at on page `i` (at zoom `z`), as the app marks what has focus:
/// the focus ring's blue, rounded, over a faint wash of it. Not saved.
pub fn pointers(s: &App, i: usize, z: f32, k: &Kit, mut e: El) -> El {
    let Some(tab) = s.tab() else { return e };
    let Some((doc, page, rects)) = &s.agents.pointers else { return e };
    if *doc != tab.id || *page != i {
        return e;
    }
    // Paper is light in both appearances.
    let ink = crate::chrome::kit(false).c.border_focus;
    for (n, r) in rects.iter().enumerate() {
        let (x0, y0, x1, y1) = (r[0].min(r[2]), r[1].min(r[3]), r[0].max(r[2]), r[1].max(r[3]));
        e = e.child(el().key(format!("agent-pointer-{n}")).absolute(x0 * z - 4.0, y0 * z - 4.0).size((x1 - x0) * z + 8.0, (y1 - y0) * z + 8.0).radius(k.radius.md).border(2.0, ink).fill(ink.alpha(0.08)));
    }
    e
}

/// A button's words and what it does.
type Action = (String, fn(&mut App, &mut Tx));

/// Settings' Agents page: who's working now (with Stop), OpenCode, and other apps.
pub(super) fn page(s: &App, k: &Kit) -> El {
    use crate::settings::{section, setting_with};
    let c = &k.c;
    let words = |w: String| text(w).font(k.ty.small).color(c.text_muted).wrap().w_full();
    let warn = |w: String| text(w).font(k.ty.small).color(c.danger.fg).wrap().w_full();
    let button = |label: String, key: &'static str, f: fn(&mut App, &mut Tx)| Button::new(label).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press_tx(f).build(k).key(key);
    let mut page = col().key("agents-page").w_full().gap(24.0);
    // While one works: a line saying so, with Stop, above the rest.
    if let Some(w) = s.agents.working.as_ref().filter(|w| !s.agents.stopped.contains(&w.session)) {
        let stop = Button::new(t::agents_stop()).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(super::stop).build(k).key("agents-settings-stop");
        page = page.child(section(k, "agents-working", None, vec![setting_with(k, "agents-working", &t::agents_working_now(w.session.name()), None, Some(stop))]));
    }
    let connected = super::pref(super::PREF_OPENCODE);
    let status = super::opencode::status();
    // Its server is too old: the command updated and the server not (restart it), the command old
    // too (update it from here), or no command found (its website).
    let too_old = |running: String| -> (String, Option<Action>) {
        match super::opencode::installed_version() {
            Some(i) if super::opencode::new_enough(&i) => (t::agents_opencode_server_old(i, running), Some((t::agents_restart_server().to_string(), restart))),
            Some(_) => (t::agents_opencode_too_old(running), Some((t::agents_update_opencode().to_string(), update))),
            None => (t::agents_opencode_too_old(running), Some((t::agents_get_opencode().to_string(), get_opencode))),
        }
    };
    let (mut about, mut action): (String, Option<Action>) = match status.clone() {
        _ if connected => match status.clone() {
            Status::Connected { .. } => (t::agents_opencode_connected().to_string(), Some((t::agents_disconnect().to_string(), disconnect))),
            Status::TooOld(v) => too_old(v),
            Status::NotOurs => (t::agents_opencode_not_ours().to_string(), Some((t::agents_disconnect().to_string(), disconnect))),
            _ => (t::agents_opencode_not_running().to_string(), Some((t::agents_disconnect().to_string(), disconnect))),
        },
        Status::NotInstalled => (t::agents_opencode_not_installed().to_string(), Some((t::agents_get_opencode().to_string(), get_opencode))),
        Status::TooOld(v) => too_old(v),
        Status::Unknown => (t::agents_opencode_about().to_string(), None),
        _ => (t::agents_opencode_about().to_string(), Some((t::agents_connect().to_string(), connect))),
    };
    // An update or restart the person started: while it runs, its button stays, running (below),
    // and the line says what's happening; if it failed, its message, with the website when the
    // update itself failed (an install `opencode upgrade` can't update).
    let mut failed = false;
    let mut running = false;
    match super::opencode::job() {
        Job::Updating | Job::Restarting(true) => {
            about = if super::opencode::job() == Job::Updating { t::agents_updating_opencode() } else { t::agents_restarting_server() }.to_string();
            action = Some((t::agents_update_opencode().to_string(), update));
            running = true;
        }
        Job::Restarting(false) => {
            about = t::agents_restarting_server().to_string();
            action = Some((t::agents_restart_server().to_string(), restart));
            running = true;
        }
        Job::UpdateFailed(e) if matches!(status, Status::TooOld(_)) => {
            about = t::agents_update_failed(e);
            action = Some((t::agents_get_opencode().to_string(), get_opencode));
            failed = true;
        }
        Job::RestartFailed(e) if matches!(status, Status::TooOld(_)) => {
            about = t::agents_restart_failed(e);
            action = Some((t::agents_restart_server().to_string(), restart));
            failed = true;
        }
        _ => {}
    }
    // Beta beside the name, as OpenCode desktop tags a provider (`widgets::badge`): the client MCP
    // it uses is still experimental in OpenCode.
    let title = row().gap(8.0).center_y().child(text(t::agents_opencode().to_string()).font(k.ty.ui_medium).color(c.text_strong)).child(Badge::new(t::agents_beta()).build(k));
    let about = if failed { warn(about) } else { words(about) };
    let control = action.map(|(label, f)| if running { running_button(k, label) } else { button(label, "agents-opencode-button", f) });
    let opencode = crate::settings::setting_titled("agents-opencode", title, Some(about), control);
    page = page.child(section(k, "agents-opencode", None, vec![opencode]));
    let on = super::local::enabled();
    let switch = Switch::new(on).label(t::agents_local_switch(crate::brand::NAME)).hide_label().on_toggle(|_: &mut App| super::set_local(!super::local::enabled())).build(crate::chrome::switch_kit(k.dark)).key("agents-local-switch");
    let n = super::local::connected();
    let local_about = if on && n > 0 { t::agents_local_connected(n.to_string()) } else { t::agents_local_about(crate::brand::NAME) };
    // Copy setup once it's on: what an agent app needs is this install's command.
    let copy = on.then(|| Button::new(t::agents_copy_setup().to_string()).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press_tx(setup_menu).build(k).key("agents-copy-setup"));
    let controls = row().gap(12.0).center_y().children(copy).child(switch);
    let local = setting_with(k, "agents-local", t::agents_local(), Some(words(local_about)), Some(controls));
    page.child(section(k, "agents-local", None, vec![local]))
}

/// A button whose action is running (DESIGN.md): its width kept by its label, unseen, and Rune's
/// activity spinner over it; it can't be pressed again meanwhile.
fn running_button(k: &Kit, label: String) -> El {
    let spin = Spinner::new().size(14.0).color(k.c.icon_muted).build(k);
    Button::new(label.clone())
        .variant(ButtonVariant::Loading)
        .control_size(ControlSize::Regular)
        .label_with(move |font, ink| el().child(text(label).font(font).color(ink).opacity(0.0)).child(row().absolute(0.0, 0.0).w_full().h_full().center().child(spin)))
        .build(k)
        .key("agents-opencode-button")
}

fn connect(_: &mut App, _: &mut Tx) {
    super::set_opencode(true);
}

fn disconnect(s: &mut App, _: &mut Tx) {
    super::set_opencode(false);
    super::let_go(s, &super::Host::OpenCode);
}

fn update(_: &mut App, _: &mut Tx) {
    super::opencode::update();
}

fn restart(_: &mut App, _: &mut Tx) {
    super::opencode::restart();
}

fn get_opencode(_: &mut App, tx: &mut Tx) {
    let _ = tx.open_url("https://opencode.ai/download");
}

/// Copy setup: the server's entry for each agent app, with this install's command.
fn setup_menu(s: &mut App, _tx: &mut Tx) {
    use crate::own_menu::{At, Item, Rows};
    let rows = Rows::new()
        .item(Item::new("claude", t::agents_copy_claude()))
        .item(Item::new("cursor", t::agents_copy_cursor()))
        .item(Item::new("codex", t::agents_copy_codex()))
        .item(Item::new("json", t::agents_copy_json()))
        .done();
    crate::own_menu::open(s, t::agents_copy_setup(), rows, At::Under("agents-copy-setup".into()), |_, picked, tx| tx.copy(setup(picked)));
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
