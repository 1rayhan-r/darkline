//! Interleave and Deinterleave: the selected pages put in their duplex order (fronts, then backs)
//! or taken back out of it, in their places, in one step.

use crate::app::App;
use reader_ops::edit::Pick;
use std::collections::BTreeSet;

/// Interleave (fronts, then backs: the first half then the second), or Deinterleave, the
/// selected pages in their places; one step.
pub fn interleave(s: &mut App, how: Order) {
    let Some(tab) = s.tab() else { return };
    let sel: Vec<usize> = tab.edit.selected.iter().copied().collect();
    if sel.len() < 2 || crate::edit::editor(s).is_none() {
        return;
    }
    let Some(ed) = s.tab().and_then(|t| t.edit.editor.as_ref()) else { return };
    let mut picks = ed.doc.picks();
    let chosen: Vec<Pick> = sel.iter().filter_map(|&p| picks.get(p).cloned()).collect();
    let order: Vec<usize> = arrange(chosen.len(), how);
    for (slot, &from) in sel.iter().zip(&order) {
        picks[*slot] = chosen[from];
    }
    let select: BTreeSet<usize> = sel.iter().copied().collect();
    crate::edit::set_pages(s, picks, select);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Interleave,
    BacksReversed,
    Deinterleave,
}

/// Where each of `n` pages comes from, in the new order.
fn arrange(n: usize, how: Order) -> Vec<usize> {
    let h = n.div_ceil(2);
    match how {
        Order::Interleave | Order::BacksReversed => {
            let mut out = Vec::with_capacity(n);
            for k in 0..h {
                out.push(k);
                let b = if how == Order::BacksReversed { n.checked_sub(k + 1).filter(|b| *b >= h) } else { Some(h + k).filter(|b| *b < n) };
                if let Some(b) = b {
                    out.push(b);
                }
            }
            out
        }
        Order::Deinterleave => (0..n).step_by(2).chain((1..n).step_by(2)).collect(),
    }
}
