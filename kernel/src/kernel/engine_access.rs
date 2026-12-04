//! The layout engine tree, for tests that read its counters and presentation.
use super::*;

impl Kernel {
    /// Nodes the layout engine holds: the live nodes, when every removal
    /// reached it.
    pub(crate) fn engine_nodes(&self) -> usize {
        self.layout
            .as_deref()
            .and_then(LayoutMirror::tree_ref)
            .map_or(0, LayoutTree::node_count)
    }

    /// The engine tree (tests read its counters and presentation).
    pub(crate) fn tree(&self) -> &LayoutTree {
        self.layout
            .as_deref()
            .and_then(LayoutMirror::tree_ref)
            .expect("a mirrored kernel")
    }

    /// The engine tree, mutably.
    pub(crate) fn tree_mut(&mut self) -> &mut LayoutTree {
        engine(&mut self.layout)
    }
}
