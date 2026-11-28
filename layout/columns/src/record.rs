//! Columns an edit left alone, taken back from the container's record of
//! its last cut (LLP 1186 §2). Each recorded column names the band of the
//! unbroken content its cut read, from its start to the farthest break
//! point it weighed. A cut reads only the boxes that reach that band, so a
//! column is the same when every top-level child reaching the band is the
//! same fragment at the same place:
//!
//! - before the change, column `j` is taken back when it resumes where the
//!   record's column `j` did and no changed child, in the old content or
//!   the new, reaches its band;
//! - after the change, once a cut column's continuation is a recorded one
//!   moved by the unchanged tail's offset, and no child before the tail
//!   reaches the column it starts, in either content, every later column is
//!   the recorded one moved by that offset.
//!
//! A child's reach is its border box joined with its overflow.
use super::*;
use std::rc::Rc;

pub(super) struct Retained {
    record: Rc<ColumnRecord>,
    /// The topmost reach of any changed child, new and old: a child from
    /// the first that is not the same fragment at the same place.
    changed_top: [U; 2],
    /// The unchanged tail: its first index in the new and the old content,
    /// the block offset it moved by, and the reach of every child before it
    /// in the new and the old content.
    suffix: Option<(usize, usize, U)>,
    before_tail: [Vec<(U, U)>; 2],
    /// The old column from which the remaining columns are taken back.
    pub tail: Option<usize>,
    pub prefix_done: bool,
}

fn resume(bytes: &Option<Vec<u8>>) -> Option<Option<Resume>> {
    match bytes {
        None => Some(None),
        Some(bytes) => Resume::from_bytes(bytes).map(Some),
    }
}

/// The block extent a child at `top` reaches: its border box joined with
/// its overflow.
fn reach(ctx: &StepContext<'_>, c: &PlacedChild) -> (U, U) {
    let f = ctx.arena.get(c.fragment);
    let top = c.offset.y;
    let low = top + f.overflow.y.min(ZERO);
    let high = top + f.size.height.max(f.overflow.y + f.overflow.height);
    (low, high)
}

/// Whether a box reaching `extent` can have a piece in, or a break point of,
/// a column whose cut read `start..=end`. A box ending at the start is
/// before it unless it also starts there.
fn touches((low, high): (U, U), start: U, end: U) -> bool {
    low <= end && (high > start || (high == start && low == start))
}

impl Retained {
    pub fn new(
        ctx: &StepContext<'_>,
        new: &Fragment,
        column_width: U,
        block_size: U,
    ) -> Option<Self> {
        let record = ctx.arena.column_record(ctx.node)?;
        if record.node != ctx.node
            || record.column_width != column_width
            || record.block_size != block_size
            || !ctx.arena.contains(record.content)
        {
            return None;
        }
        let old = ctx.arena.get(record.content);
        if old.node != ctx.node || record.columns.iter().any(|c| resume(&c.next).is_none()) {
            return None;
        }
        let (new_len, old_len) = (new.children.len(), old.children.len());
        let prefix = (0..new_len.min(old_len))
            .find(|&i| new.children.get(i) != old.children.get(i))
            .unwrap_or(new_len.min(old_len));
        let mut moved = None;
        let mut tail = 0;
        while tail < new_len - prefix && tail < old_len - prefix {
            let a = new.children.get(new_len - 1 - tail).unwrap();
            let b = old.children.get(old_len - 1 - tail).unwrap();
            let delta = a.offset.y - b.offset.y;
            if a.fragment != b.fragment
                || a.offset.x != b.offset.x
                || moved.is_some_and(|m| m != delta)
            {
                break;
            }
            moved = Some(delta);
            tail += 1;
        }
        // A tail that did not move is unchanged in place too.
        let still = if moved == Some(ZERO) { tail } else { 0 };
        let topmost = |content: &Fragment, len: usize| {
            (prefix..len - still)
                .map(|i| reach(ctx, &content.children.get(i).unwrap()).0)
                .min()
                .unwrap_or(U::MAX)
        };
        let changed_top = [topmost(new, new_len), topmost(&old, old_len)];
        let suffix = moved.map(|delta| (new_len - tail, old_len - tail, delta));
        let before = |content: &Fragment, end: usize| {
            (0..end)
                .map(|i| reach(ctx, &content.children.get(i).unwrap()))
                .collect()
        };
        let before_tail = match suffix {
            Some((first_new, first_old, _)) => [before(new, first_new), before(&old, first_old)],
            None => [Vec::new(), Vec::new()],
        };
        Some(Self {
            record,
            changed_top,
            suffix,
            before_tail,
            tail: None,
            prefix_done: false,
        })
    }

    /// Column `j` of the record, when it resumes at `at`, as the record's
    /// did, and no changed child reaches the band its cut read.
    pub fn prefix_column(&self, j: usize, at: &Resume) -> Option<(RecordedColumn, Option<Resume>)> {
        let column = self.record.columns.get(j)?;
        let previous = match j.checked_sub(1) {
            Some(previous) => resume(&self.record.columns[previous].next)??,
            None => Resume::default(),
        };
        let next = resume(&column.next)??;
        (previous == *at
            && column.start == at.start()
            && column.reach < self.changed_top[0]
            && column.reach < self.changed_top[1])
            .then(|| (column.clone(), Some(next)))
    }

    /// The old column after which every column is the same as recorded,
    /// when `next`, the continuation of a column just cut, is a recorded
    /// continuation moved by the tail's offset and no child before the tail
    /// reaches a column from there on, in the new content or the old.
    pub fn converge(&self, next: &Resume, root: NodeKey) -> Option<usize> {
        let (first_new, first_old, delta) = self.suffix?;
        let shift = first_new as i64 - first_old as i64;
        let m = (1..self.record.columns.len()).find(|&m| {
            resume(&self.record.columns[m - 1].next)
                .flatten()
                .is_some_and(|old| next.moved_from(&old, delta, root, shift))
        })?;
        let clear = self.record.columns[m..].iter().all(|column| {
            let [new, old] = &self.before_tail;
            let (start, reach) = (column.start, column.reach);
            !old.iter().any(|&e| touches(e, start, reach))
                && !new
                    .iter()
                    .any(|&e| touches(e, start + delta, reach + delta))
        });
        clear.then_some(m)
    }

    /// The recorded column `m` of the unchanged tail, moved into the new
    /// content: its pieces and band, and where the next resumes.
    pub fn column(&self, m: usize, root: NodeKey) -> Option<(RecordedColumn, Option<Resume>)> {
        let (first_new, first_old, delta) = self.suffix?;
        let column = self.record.columns.get(m)?;
        let shift = first_new as i64 - first_old as i64;
        let next = resume(&column.next)?.map(|next| next.moved(delta, root, shift));
        let moved = RecordedColumn {
            pieces: column.pieces.clone(),
            next: next.as_ref().map(Resume::to_bytes),
            start: column.start + delta,
            reach: column.reach + delta,
        };
        Some((moved, next))
    }
}
