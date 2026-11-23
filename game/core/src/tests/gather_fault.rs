use super::*;

pub(super) fn gather_marks(
    columns: impl Iterator<Item = impl Iterator<Item = u32>>,
    _members: &[u32],
    scopes: &Scopes,
) -> Vec<u32> {
    let (mut dirty, mut rows, mut next) = (vec![], vec![], vec![]);
    for column in columns {
        rows.clear();
        rows.extend(column);
        scopes.count(|w| {
            w.visited += 1 + rows.len() as u64;
            w.copied += rows.len() as u64;
        });
        if scopes.fault(PresentFault::GatherBySort) {
            dirty.extend_from_slice(&rows);
            scopes.count(|w| w.copied += rows.len() as u64);
        } else {
            let compared = union(&dirty, &rows, &mut next);
            scopes.count(|w| {
                w.comparisons += compared;
                w.visited += (dirty.len() + rows.len()) as u64;
                w.copied += if scopes.fault(PresentFault::SkipTailCount) {
                    compared
                } else {
                    next.len() as u64
                };
            });
            std::mem::swap(&mut dirty, &mut next);
        }
    }
    if scopes.fault(PresentFault::GatherBySort) {
        dirty.sort_unstable_by(|a, b| {
            scopes.count(|w| w.comparisons += 1);
            a.cmp(b)
        });
        dirty.dedup();
    }
    scopes.count(|w| {
        w.gathered += dirty.len() as u64;
        w.allocated += (dirty.capacity() + rows.capacity() + next.capacity()) as u64;
    });
    dirty
}
