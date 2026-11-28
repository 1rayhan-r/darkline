//! About (the app menu's first item on macOS, the ≡ menu's File elsewhere): a card over the
//! window with the app's icon, its pixels popping in, the name, the version and the commit it was
//! built from, Copy Version, links, and the maker's wordmark at the foot. Nothing is read or decoded
//! until it opens; Esc, ⌘W, × or a click outside close it.

use crate::app::App;
use crate::brand;
use reader_i18n::t;
use rune::{Beat, Color, Cursor, Easing, El, Icon, ScrollSpec, Sequence, TextStyle, Transition, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit};
use rune_theme_opencode::icons as ic;
use std::sync::{Mutex, OnceLock};

#[derive(Default)]
pub struct About {
    pub open: bool,
    /// Acknowledgements, in place of the card's front.
    credits: bool,
    copied: bool,
    /// Counts the openings: the card's key, so the icon's pixels pop in each time.
    shown: u32,
}

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Anomaly's wordmark (its press kit's), drawn as vector paths in the text colour.
const WORDMARK: &str = include_str!("../assets/about/anomaly-wordmark.svg");
/// build.rs: name, version and licence of every third-party crate in this build, a crate a line.
const CRATES: &str = include_str!(concat!(env!("OUT_DIR"), "/acknowledgements.tsv"));
/// The app icon's own 32 px drawing: its pixels are the derringer's.
const ICON_32: &str = include_str!("../assets/icon/icon-32.svg");
const SIZE: (f32, f32) = (360.0, 480.0);

pub fn open(s: &mut App, tx: &mut Tx) {
    tx.animated();
    let a = &mut s.about;
    a.open = true;
    a.credits = false;
    a.copied = false;
    a.shown += 1;
}

pub fn close(s: &mut App) {
    s.about.open = false;
}

/// The menu item's title, "About Derringer", in the current language.
pub fn title() -> &'static str {
    static TITLES: Mutex<Vec<(reader_i18n::Language, &'static str)>> = Mutex::new(Vec::new());
    let lang = reader_i18n::Language::current();
    let mut titles = TITLES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, title)) = titles.iter().find(|(l, _)| *l == lang) {
        return title;
    }
    // One per language the app is shown in, at most fifteen.
    let title: &'static str = Box::leak(t::about_app(brand::NAME).into_boxed_str());
    titles.push((lang, title));
    title
}

/// What Copy Version puts on the clipboard, for a bug report.
fn report() -> String {
    format!("{} {VERSION} ({} {}), {} {}", brand::NAME, reader_log::COMMIT, reader_log::COMMIT_DATE, std::env::consts::OS, std::env::consts::ARCH)
}

/// The crates besides hayro's, vello's and Rune's own, for "and N other open-source crates".
fn others() -> usize {
    let family = |n: &str| n.starts_with("hayro") || n.starts_with("vello") || n == "rune" || n.starts_with("rune-") || n.starts_with("rune_");
    CRATES.lines().filter(|l| !family(l.split('\t').next().unwrap_or(""))).count()
}

fn hex(v: &str) -> Color {
    rune::color::hex(v).unwrap_or(Color::BLACK)
}

/// The icon's colours (`icon-32.svg`), the same in both appearances.
const TILE: &str = "#111111";
const RED: &str = "#f84b4b";

/// The derringer's pixels on the icon's 32 grid: `[x, y]`, from the red group of `icon-32.svg`.
fn pixels() -> &'static [[u8; 2]] {
    static CELLS: OnceLock<Vec<[u8; 2]>> = OnceLock::new();
    CELLS.get_or_init(|| {
        let red = ICON_32.split(&format!("<g fill=\"{RED}\">")).nth(1).unwrap_or("");
        let attr = |tag: &str, name: &str| tag.split(&format!(" {name}=\"")).nth(1).and_then(|v| v.split('"').next()).and_then(|v| v.parse::<u8>().ok());
        red.split("<rect")
            .skip(1)
            .filter_map(|t| Some((attr(t, "x")?, attr(t, "y")?, attr(t, "width")?, attr(t, "height")?)))
            .flat_map(|(x, y, w, h)| (0..w).flat_map(move |i| (0..h).map(move |j| [x + i, y + j])))
            .collect()
    })
}

/// A pixel arriving: from nothing, a little past its size, then settling.
const POP: &[Beat] = &[
    Beat::new(0.0).opacity(0.0).scale(0.3),
    Beat::new(0.16).opacity(1.0).scale(1.18).easing(Easing::EASE_OUT),
    Beat::new(0.28).opacity(1.0).scale(1.0).easing(Easing::EASE_IN_OUT),
];

/// The app icon at `size` points, drawn from its pixels, which pop in left to right a little out
/// of step. Under Reduce Motion the sequences land at once: the icon, still.
fn derringer(size: f32) -> El {
    // The tile spans 3..29 of the icon's 32: the drawing's own margin is the card's.
    let u = size / 26.0;
    let mut tile = el().key("derringer").size(size, size).radius(size * 0.2237).continuous_corners().fill(hex(TILE)).role("img").label(t::about_icon(brand::NAME));
    for &[x, y] in pixels() {
        let (px, py) = ((x as f32 - 3.0) * u, (y as f32 - 3.0) * u);
        // A pixel's own small offset, so the wave doesn't read as a wipe.
        let jitter = ((x as u32 * 7 + y as u32 * 13) % 5) as f64 * 0.014;
        tile = tile.child(el().key(format!("px-{x}-{y}")).absolute(px, py).size(u + 0.25, u + 0.25).fill(hex(RED)).sequence(Sequence::new(POP).delay(0.12 + (x as f64 - 9.0) * 0.024 + jitter)));
    }
    tile
}

/// The wordmark as an icon: its paths in the current colour, on a square view as wide as the art,
/// which fills its top (1639 × 719), so an icon `w` wide draws it `w` × 0.439 at its top.
fn wordmark() -> &'static Icon {
    static ICON: OnceLock<Icon> = OnceLock::new();
    ICON.get_or_init(|| {
        let inner = WORDMARK.split_once('>').map_or("", |(_, rest)| rest).rsplit_once("</svg>").map_or("", |(body, _)| body);
        Icon { name: "anomaly-wordmark", view: 1639.0, body: Box::leak(inner.replace("fill=\"white\"", "fill=\"currentColor\"").into_boxed_str()) }
    })
}

/// The maker's wordmark, `w` wide, in `color`; it links to the maker.
fn maker(w: f32, color: Color) -> El {
    el().key("maker")
        .size(w, (w * 719.0 / 1639.0).ceil())
        .role("link")
        .label(brand::MAKER)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .on_press_tx(|_: &mut App, tx: &mut Tx| {
            let _ = tx.open_url(brand::MAKER_URL);
        })
        .child(rune::icon(wordmark(), w).color(color).absolute(0.0, 0.0).a11y_hidden())
}

fn display(k: &Kit, size: f32) -> TextStyle {
    TextStyle { size, weight: 650.0, tracking: -0.02 * size, ..k.ty.ui_medium }.lh(size * 1.15)
}

/// A link: muted, brighter under the pointer, ↗ when it leaves the app.
fn link(k: &Kit, key: &str, label: &str, out: bool, press: impl Fn(&mut App, &mut Tx) + 'static) -> El {
    let mut r = row()
        .key(key.to_string())
        .gap(3.0)
        .center_y()
        .role("link")
        .label(label.to_string())
        .cursor(Cursor::Pointer)
        .focusable(true)
        .hover_group()
        .on_press_tx(press)
        .child(text(label.to_string()).font(k.ty.small_medium).color(k.c.text_muted).hover(k.c.text_strong));
    if out {
        r = r.child(rune::icon(&ic::ARROW_UP_RIGHT, 12.0).color(k.c.icon_faint).hover(k.c.icon_base));
    }
    r
}

/// Website · Source · Licence · Acknowledgements, wrapping in a long language, each after the
/// first keeping its dot.
fn links(k: &Kit) -> El {
    let credits = |s: &mut App, _: &mut Tx| s.about.credits = true;
    let all = [
        link(k, "website", t::about_website(), true, |_, tx| {
            let _ = tx.open_url(brand::WEBSITE);
        }),
        link(k, "source", t::about_source(), true, |_, tx| {
            let _ = tx.open_url(brand::SOURCE);
        }),
        link(k, "licence", t::about_licence(), false, credits),
        link(k, "acknowledgements", t::about_acknowledgements(), false, credits),
    ];
    let dot = || text("·").font(k.ty.small).color(k.c.text_faint);
    row().max_w(SIZE.0 - 32.0).flex_wrap().justify_center().gap(8.0).children(all.into_iter().enumerate().map(|(i, l)| if i == 0 { l } else { row().gap(8.0).center_y().child(dot()).child(l) }))
}

fn copy_button(s: &App, k: &Kit) -> El {
    Button::new(if s.about.copied { t::about_copied() } else { t::about_copy_version() })
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Regular)
        .on_press_tx(|s: &mut App, tx: &mut Tx| {
            tx.copy(report());
            s.about.copied = true;
        })
        .build(k)
        .key("copy-version")
        .preserve_focus_on_press(true)
}

/// "Version 0.1.0 · 0992c51ab · 2026-11-27": selectable, for whoever would rather copy a part.
fn version(k: &Kit) -> El {
    let mut line = format!("{} · {}", t::about_version(VERSION), reader_log::COMMIT);
    if !reader_log::COMMIT_DATE.is_empty() {
        line = format!("{line} · {}", reader_log::COMMIT_DATE);
    }
    text(line).font(k.ty.mono).color(k.c.text_faint).selectable(true).key("version")
}

/// "Built on hayro, vello, Rune and 521 other open-source crates.", opening Acknowledgements.
fn built_on(k: &Kit) -> El {
    text(t::about_built_on(others() as u64))
        .font(k.ty.small)
        .color(k.c.text_faint)
        .hover(k.c.text_muted)
        .wrap()
        .align(rune::Align::Center)
        .max_w(SIZE.0 - 24.0)
        .cursor(Cursor::Pointer)
        .role("link")
        .focusable(true)
        .on_press(|s: &mut App| s.about.credits = true)
        .key("built-on")
}

fn front(s: &App, k: &Kit) -> El {
    let c = &k.c;
    col()
        .size(SIZE.0, SIZE.1)
        .items_center()
        .pt(40.0)
        .child(derringer(112.0))
        .child(text(brand::NAME).font(display(k, 28.0)).color(c.text_strong).mt(22.0))
        .child(text(t::about_tagline()).font(k.ty.ui).color(c.text_muted).wrap().align(rune::Align::Center).max_w(SIZE.0 - 48.0).mt(4.0))
        .child(version(k).mt(18.0))
        .child(copy_button(s, k).mt(14.0))
        .child(el().grow(1.0))
        .children((!CRATES.is_empty()).then(|| built_on(k).mb(14.0)))
        .child(links(k))
        .child(el().w_full().h(1.0).fill(c.border_muted).mt(20.0))
        .child(row().h(64.0).gap(10.0).center_y().child(text(t::about_by()).font(k.ty.small).color(c.text_faint)).child(maker(104.0, c.text_strong)))
}

/// The licence and the crates it's built with, all of them listed.
fn credits(k: &Kit) -> El {
    let c = &k.c;
    static LIST: OnceLock<(String, usize)> = OnceLock::new();
    let (list, n) = LIST.get_or_init(|| {
        let rows: Vec<String> = CRATES
            .lines()
            .filter_map(|l| {
                let mut f = l.split('\t');
                Some(format!("{} {}  {}", f.next()?, f.next()?, f.next()?))
            })
            .collect();
        (rows.join("\n"), rows.len())
    });
    let back = row()
        .key("about-back")
        .gap(4.0)
        .center_y()
        .role("button")
        .label(t::about_back())
        .cursor(Cursor::Pointer)
        .focusable(true)
        .on_press(|s: &mut App| s.about.credits = false)
        .child(rune::icon(&ic::CHEVRON_LEFT, 14.0).color(c.icon_muted))
        .child(text(t::about_back()).font(k.ty.small_medium).color(c.text_muted));
    col()
        .size(SIZE.0, SIZE.1)
        .padding(24.0)
        .gap(10.0)
        .child(back)
        .child(text(t::about_acknowledgements()).font(display(k, 20.0)).color(c.text_strong).mt(6.0))
        .child(text(t::about_licence_text(brand::NAME)).font(k.ty.ui).color(c.text_muted).wrap().w_full())
        .child(text(t::about_crates(*n as u64)).font(k.ty.ui).color(c.text_base).wrap().w_full())
        .child(col().w_full().grow(1.0).min_h(0.0).radius(8.0).fill(c.layer_02).padding(12.0).scroll(ScrollSpec::default()).child(text(list.clone()).font(TextStyle { size: 11.0, ..k.ty.mono }.lh(16.0)).color(c.text_muted).selectable(true).wrap().w_full()))
}

/// The card, over the window's other layers.
pub fn dialog(s: &App, k: &Kit, layer: &mut Vec<El>) {
    if !s.about.open {
        return;
    }
    let body = if s.about.credits { credits(k) } else { front(s, k) };
    let close_button = IconButton::new(k.glyph.close).variant(IconButtonVariant::Ghost).control_size(ControlSize::Regular).label(t::close()).on_press(close).build(k).key("about-close").preserve_focus_on_press(true);
    let card = el()
        .key(format!("about-{}", s.about.shown))
        .role("dialog")
        .label(title())
        .size(SIZE.0, SIZE.1)
        .radius(14.0)
        .clip_rounded(14.0)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_muted)
        .child(body)
        .child(el().absolute(SIZE.0 - 36.0, 10.0).child(close_button))
        .transition(Transition::scale(0.96).combined(Transition::opacity()))
        .enter_in_instant()
        .modal(true, close);
    layer.push(el().key("about-scrim").absolute(0.0, 0.0).w_full().h_full().fill(k.c.scrim).a11y_hidden());
    layer.push(col().key("about-layer").absolute(0.0, 0.0).w_full().h_full().center().child(k.elevate(card, &k.elevation.overlay)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runtime() -> rune::Runtime<App> {
        let mut rt = rune::Runtime::new(crate::app::init(), crate::view, crate::WINDOW, rune::Env::new(true, 2.0));
        rt.frame(0.0);
        rt
    }

    #[test]
    fn the_derringer_is_the_icons_own_pixels() {
        let cells = pixels();
        assert_eq!(cells.len(), 92, "icon-32.svg's red runs");
        assert!(cells.iter().all(|&[x, y]| (3..29).contains(&x) && (3..29).contains(&y)), "inside the tile");
    }

    #[test]
    fn the_crates_are_this_builds_own() {
        let names: Vec<&str> = CRATES.lines().filter_map(|l| l.split('\t').next()).collect();
        assert!(names.len() > 100, "cargo metadata's list: {}", names.len());
        assert!(["hayro-interpret", "vello_cpu", "rune", "serde"].iter().all(|n| names.contains(n)), "the crates About names, and the rest");
        assert!(!names.iter().any(|n| n.starts_with("reader-")), "not the workspace's own");
        assert!(others() > 0 && others() < names.len());
    }

    #[test]
    fn about_opens_from_the_menu_and_closes_on_esc_cmd_w_its_button_and_a_click_outside() {
        let mut rt = runtime();
        let tabs = rt.state.tabs.len();
        assert!(crate::menu::entries().iter().any(|e| e.title() == title()), "off macOS: the ≡ menu's (macOS: `MenuItem::about`)");
        for (how, close) in [("Esc", 0), ("⌘W", 1), ("×", 2), ("a click outside", 3)] {
            rt.update(open);
            rt.frame(1.0);
            assert!(rt.find("about-close").is_some(), "{how}: open");
            match close {
                0 => rt.key(rune::KeyEvent::from(rune::Key::Escape)),
                1 => rt.update(|s, tx| {
                    crate::keys::on_key(s, &rune::KeyEvent::from(rune::Key::Command('w')), tx);
                }),
                2 => {
                    let (x, y) = rt.find("about-close").unwrap();
                    rt.pointer_down(x, y);
                    rt.pointer_up(x, y);
                }
                _ => {
                    rt.pointer_down(8.0, 8.0);
                    rt.pointer_up(8.0, 8.0);
                }
            }
            rt.frame(2.0);
            assert!(!rt.state.about.open, "{how} closes it");
            assert_eq!(rt.state.tabs.len(), tabs, "{how}: no tab closed with it");
        }
    }

    #[test]
    fn copy_version_names_the_build() {
        let r = report();
        assert!(r.starts_with(&format!("{} {VERSION} ({}", brand::NAME, reader_log::COMMIT)), "{r}");
        assert!(r.ends_with(std::env::consts::ARCH), "{r}");
    }
}
