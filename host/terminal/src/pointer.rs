//! Presented-frame hit-testing, modal isolation, and wheel routing (LLP 1211 D3/D6).
//!
//! Every pointer query reads solely from the last flushed [`Painted`] frame so input
//! can never hit an unshown dialog or a stale layout box (P12).

use crate::grid::CellRect;
use crate::paint::Painted;

/// What a cell coordinate hits in the presented painting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hit {
    /// An inline Markdown/text link run (`node`, `href`).
    Run { node: u32, href: String },
    /// An interactive node (button, field, link, pressable).
    Node(u32),
    /// Outside an open modal layer (for dismiss / backdrop click).
    OutsideLayer,
    /// Nothing interactive at this cell.
    None,
}

/// Resolve a cell coordinate `(col, row)` against a presented [`Painted`] frame.
pub fn hit_test(painted: &Painted, col: i32, row: i32) -> Hit {
    if let Some(layer) = painted.layer {
        if !layer.contains(col, row) {
            return Hit::OutsideLayer;
        }
    }
    for (node, rect, href) in painted.runs.iter().rev() {
        if rect.contains(col, row) {
            return Hit::Run {
                node: *node,
                href: href.clone(),
            };
        }
    }
    for &(node, rect) in painted.hits.iter().rev() {
        if rect.contains(col, row) {
            return Hit::Node(node);
        }
    }
    Hit::None
}

/// Find the topmost scrollable node containing `(col, row)` in the presented frame.
pub fn scroller_at(painted: &Painted, col: i32, row: i32) -> Option<(u32, CellRect, f32)> {
    if let Some(layer) = painted.layer {
        if !layer.contains(col, row) {
            return None;
        }
    }
    painted
        .scrollers
        .iter()
        .rev()
        .find(|(_, rect, _)| rect.contains(col, row))
        .copied()
}

/// First presented scroller (for keyboard scrolling when no control is focused).
pub fn primary_scroller(painted: &Painted) -> Option<(u32, CellRect, f32)> {
    painted.scrollers.first().copied()
}
