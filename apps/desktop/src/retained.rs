//! Rune's retained layer, opted into on the app's scrolling surfaces.
//!
//! A viewport marked with it keeps the instances it already encoded: while a wheel or trackpad
//! scrolls it, Rune can re-pose that layer with a 16-byte projection update instead of rebuilding
//! the view, laying it out again and re-uploading every instance (`El::retained_layer`, and the
//! pose-only fast path behind it). Rune admits that only while the scroll stays inside what the
//! layer has painted: a list that needs a row it hasn't built, or a surface that changes for
//! another reason, takes an ordinary frame and re-arms from there. Nothing on screen changes with
//! or without it, and a surface Rune declines keeps the ordinary path for that frame.
//!
//! The layer is keyed by id, so each surface has its own: two live surfaces under one id fall
//! back to the ordinary path.

use rune::present::{PopulatedRange, RetainedLayerId, RetainedLayerSpec, ScrollConfig};

/// A scrolling surface that opts in, one id each (Rune keys its captured layer by it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// The sidebar's thumbnails.
    Pages,
    /// Reading mode's column of text.
    Reading,
    /// The command palette's list.
    Palette,
    /// The notes panel.
    Notes,
    /// Settings, which scroll their sections.
    Settings,
    /// About's list of versions.
    About,
    /// The stamp picker's list.
    Stamps,
}

impl Surface {
    /// Every surface, for the trace that says which of them Rune holds as a layer.
    pub const ALL: [Surface; 7] = [
        Self::Pages,
        Self::Reading,
        Self::Palette,
        Self::Notes,
        Self::Settings,
        Self::About,
        Self::Stamps,
    ];

    /// Its name in the trace.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Pages => "pages",
            Self::Reading => "reading",
            Self::Palette => "palette",
            Self::Notes => "notes",
            Self::Settings => "settings",
            Self::About => "about",
            Self::Stamps => "stamps",
        }
    }

    const fn id(self) -> u64 {
        match self {
            Self::Pages => 1,
            Self::Reading => 2,
            Self::Palette => 3,
            Self::Notes => 4,
            Self::Settings => 5,
            Self::About => 6,
            Self::Stamps => 7,
        }
    }
}

/// The layer for a vertical Rune scroll viewport. `PopulatedRange::default()` has Rune resolve the
/// range from the viewport's own maximum and height, and the offset it starts from is the
/// viewport's scroll state, not this: the two are only needed for a layer Rune scrolls itself.
pub fn scroll(surface: Surface) -> RetainedLayerSpec {
    RetainedLayerSpec::new(RetainedLayerId(surface.id()))
        .with_scroll(ScrollConfig::vertical(PopulatedRange::default(), 0.0))
}

/// When tracing, names the surfaces Rune is holding as layers and says when that set changes: a
/// surface that never appears was declined at capture time (a clip, a raised descendant, a nested
/// layer or an effect in its subtree), and one that leaves fell back for a frame. The frame log
/// (`READER_FRAMES`) carries the counters beside it: how many wheel frames were evaluated, how
/// many went pose-only, and why the rest didn't.
pub fn trace_layers(rt: &rune::Runtime<crate::app::App>) {
    let held: Vec<&'static str> = Surface::ALL
        .into_iter()
        .filter(|s| rt.present_layer_content(RetainedLayerId(s.id())).is_some())
        .map(Surface::name)
        .collect();
    HELD.with(|last| {
        let mut last = last.borrow_mut();
        if *last != held {
            eprintln!("trace: retained layers {held:?}");
            *last = held;
        }
    });
}

thread_local! {
    /// The surfaces Rune held on the previous traced frame.
    static HELD: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
}