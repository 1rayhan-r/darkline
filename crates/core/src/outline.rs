//! The document outline (bookmarks).

/// One outline entry. `page` is a 0-based page index when the destination resolves.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct OutlineItem {
    pub title: String,
    pub page: Option<usize>,
    /// The destination's top in page space, when it names one.
    pub top: Option<f32>,
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Vec::is_empty"))]
    pub children: Vec<OutlineItem>,
}

/// A link on a page to a place in the document (a `GoTo` action or a destination).
#[derive(Clone, Debug, PartialEq)]
pub struct PageLink {
    /// The clickable area, `[x0, y0, x1, y1]` in page space.
    pub rect: [f32; 4],
    /// Where it goes: a 0-based page, and the destination's top in page space when it names one.
    pub page: usize,
    pub top: Option<f32>,
}

impl OutlineItem {
    /// Depth-first walk with each item's depth.
    pub fn walk<'a>(items: &'a [OutlineItem], out: &mut Vec<(usize, &'a OutlineItem)>, depth: usize) {
        for item in items {
            out.push((depth, item));
            Self::walk(&item.children, out, depth + 1);
        }
    }
}
