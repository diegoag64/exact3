//! A list as a commit found it, for the turn record (`instance/turn.rs`):
//! its fields, its mounted rows forked (their slots shared), and its index,
//! which records its own changes from then on.
use super::*;

/// Every field but the index and mounted rows, named once: the destructuring
/// refuses a field this list does not name.
macro_rules! fork {
    ($c:expr, $index:expr, $mounted:expr; $($field:ident),*) => {{
        let Collection { index: _, mounted: _, $($field),* } = $c;
        Collection { index: $index, mounted: $mounted, $($field: $field.clone()),* }
    }};
}

impl Collection {
    fn fork_with(&self, index: SizeIndex) -> Collection {
        let mounted = (self.mounted.iter()).map(Mounted::kept).collect();
        fork! { self, index, mounted;
        around, preview, pending_drops, incoming, hidden, instant, view, axis, region,
        estimated_height, sizing, bootstrap_rows, declared_port, items, keys, dups,
        string_keys, any_awaiting, spacers, children, revision, data_generation, next_epoch,
        zero_heights, geometry, correction, follow_end, smooth, edge_handlers, reorderable,
        edge_armed, edge_fired, start_owed, pending, parent, nested, inner, inner_pins, kept,
        manual, restored, restored_at, target, scrolling, animating, view_offset,
        port_unknown, request, into_view_status, covered, start_offset, reach, keep, at_end,
        opens_at_end, end_travel, end_sent, reuse }
    }

    /// A whole copy: a list in a row the record forks.
    pub(in crate::instance) fn fork(&self) -> Collection {
        self.fork_with(self.index.clone())
    }

    /// What the turn record keeps of a list a commit touches; its index
    /// records its own changes from now until [`Collection::stood`].
    pub(in crate::instance) fn saved(&mut self) -> Box<Collection> {
        self.index.arm();
        let shell = SizeIndex::new(self.estimated_height).expect("a list's estimate is valid");
        Box::new(self.fork_with(shell))
    }

    /// Back to `saved`; what the commit made goes.
    pub(in crate::instance) fn put_back(&mut self, mut saved: Box<Collection>) {
        std::mem::swap(&mut self.index, &mut saved.index);
        saved.index.rollback();
        std::mem::swap(self, &mut saved);
    }

    /// The commit stood.
    pub(in crate::instance) fn stood(&mut self) {
        self.index.disarm();
    }
}

impl Mounted {
    fn kept(&self) -> Mounted {
        let Mounted {
            position,
            wrapper,
            epoch,
            token,
            preview_target,
            preview_hidden,
            undisplayed,
            published,
            row,
            awaiting,
            held,
        } = self;
        Mounted {
            position: *position,
            wrapper: *wrapper,
            epoch: *epoch,
            token: *token,
            preview_target: *preview_target,
            preview_hidden: *preview_hidden,
            undisplayed: *undisplayed,
            published: *published,
            row: row.kept(),
            awaiting: *awaiting,
            held: *held,
        }
    }
}
