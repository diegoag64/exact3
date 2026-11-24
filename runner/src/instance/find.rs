//! Locating a view's instance: its plan site and the lexical frames in force
//! there. The kernel's parent chain names every view between the root and
//! the target. A repeated region indexes each root by the row that emits it.

use super::*;

#[derive(Debug, Default)]
pub(super) struct RowLookup {
    entries: Box<[(u64, usize)]>,
    // For position keys, later views are looked up by their allocation range.
    through: ViewId,
}

impl RowLookup {
    // Aligned slot identities are even. An emitted view uses an odd key.
    fn view_key(view: ViewId) -> u64 {
        u64::from(view) * 2 + 1
    }

    /// The emitted roots and the slots identify their owning row in the current order.
    #[inline(never)]
    pub(super) fn new(
        rows: &[Row],
        through: ViewId,
        #[cfg(test)] mut work: Option<&mut InstanceWork>,
    ) -> Option<Rc<Self>> {
        if rows.is_empty() || (rows.len() == 1 && rows[0].allocated[0] == 0) {
            return None;
        }
        let mut entries = Vec::new();
        let mut views = Vec::new();
        for (position, row) in rows.iter().enumerate() {
            if let Some(slots) = &row.slots {
                entries.push((RowWrites::id(slots) as u64, position));
            }
            push_roots(&row.roots, &mut views);
            entries.extend(views.drain(..).map(|view| (Self::view_key(view), position)));
        }
        #[cfg(test)]
        let comparisons = std::cell::Cell::new(0);
        let order = stable_order(entries.len(), &|left, right| {
            #[cfg(test)]
            comparisons.set(comparisons.get() + 1);
            entries[left].0 < entries[right].0
        });
        #[cfg(test)]
        if let Some(work) = &mut work {
            work.row_index_entries += entries.len();
            work.row_index_comparisons += comparisons.get();
        }
        Some(Rc::new(Self {
            entries: order.into_iter().map(|i| entries[i]).collect(),
            through,
        }))
    }

    fn position(&self, key: u64) -> Option<usize> {
        let at = self
            .entries
            .binary_search_by_key(&key, |entry| entry.0)
            .ok()?;
        Some(self.entries[at].1)
    }

    pub(super) fn slot_position(&self, id: usize) -> Option<usize> {
        self.position(id as u64)
    }

    pub(super) fn fork(&self, rows: &[Row]) -> Option<Rc<Self>> {
        Self::new(
            rows,
            self.through,
            #[cfg(test)]
            None,
        )
    }

    fn row_for_view<'a>(index: Option<&Self>, rows: &'a [Row], view: ViewId) -> Option<&'a Row> {
        let first = rows.first()?;
        if rows.len() == 1 {
            return Some(first);
        }
        if let Some(index) = index.filter(|i| first.allocated[0] == 0 || view <= i.through) {
            return index
                .position(Self::view_key(view))
                .and_then(|at| rows.get(at));
        }
        let at = rows.partition_point(|row| row.allocated[0] <= view);
        rows.get(at.checked_sub(1)?)
            .filter(|row| view <= row.allocated[1])
    }
}

#[cfg(test)]
pub(super) struct LookupProbe {
    pub(super) use_index: bool,
    pub(super) direct_first: bool,
    pub(super) regions: usize,
}

/// Locate a root through its transparent regions and collect its lexical scopes.
fn locate<'a>(
    children: &'a [Child],
    target: ViewId,
    frames: &mut Vec<Frame>,
    scanned: &mut usize,
    #[cfg(test)] probe: &mut LookupProbe,
) -> Option<&'a NodeInst> {
    #[cfg(test)]
    let direct_first = probe.direct_first;
    #[cfg(not(test))]
    let direct_first = true;
    if direct_first {
        if let Some(node) = children.iter().find_map(|child| match child {
            Child::Node(node) if node.view == target => Some(node),
            _ => None,
        }) {
            return Some(node);
        }
    }
    let depth = frames.len();
    for child in children {
        let region = match child {
            Child::Region(region) => region,
            #[cfg(test)]
            Child::Node(node) if !direct_first && node.view == target => return Some(node),
            Child::Node(_) => continue,
        };
        #[cfg(test)]
        {
            probe.regions += 1;
        }
        let found = match &region.active {
            Active::Arm { roots, frame, .. } => {
                frames.push(frame.scope());
                locate(
                    roots,
                    target,
                    frames,
                    scanned,
                    #[cfg(test)]
                    probe,
                )
            }
            Active::Rows { rows, lookup } => {
                #[cfg(test)]
                let use_index = probe.use_index;
                let visit = |row: &'a Row| {
                    *scanned += 1;
                    frames.push(row.frame.clone());
                    let found = locate(
                        &row.roots,
                        target,
                        frames,
                        scanned,
                        #[cfg(test)]
                        probe,
                    );
                    #[cfg(test)]
                    if !use_index && found.is_none() {
                        frames.truncate(depth);
                    }
                    found
                };
                #[cfg(test)]
                if !use_index {
                    if let Some(node) = rows.iter().find_map(visit) {
                        return Some(node);
                    }
                    continue;
                }
                RowLookup::row_for_view(lookup.as_deref(), rows, target).and_then(visit)
            }
        };
        if found.is_some() {
            return found;
        }
        frames.truncate(depth);
    }
    None
}

impl NodeInst {
    /// Whether `view` is this node's or a descendant's (a pin in a row).
    pub(super) fn contains(&self, view: ViewId) -> bool {
        self.view == view
            || self.collection().is_some_and(|c| c.contains(view))
            || contains(&self.children, view)
    }
}

/// Whether `view` belongs to any instance under `children`.
pub(super) fn contains(children: &[Child], view: ViewId) -> bool {
    children.iter().any(|c| match c {
        Child::Node(n) => n.contains(view),
        Child::Region(r) => match &r.active {
            Active::Arm { roots, .. } => contains(roots, view),
            Active::Rows { rows, .. } => rows.iter().any(|row| contains(&row.roots, view)),
        },
    })
}

impl Tree {
    /// The site owning `view` and the frames in force there, following
    /// `parent` (the kernel's) from the root down; `scanned` counts the
    /// rows compared on the way.
    pub fn find(
        &self,
        view: ViewId,
        parent: impl Fn(ViewId) -> Option<ViewId>,
        scanned: &mut usize,
    ) -> Option<(NodesId, Vec<Frame>)> {
        self.find_frames(
            view,
            parent,
            scanned,
            #[cfg(test)]
            &mut LookupProbe {
                use_index: true,
                direct_first: true,
                regions: 0,
            },
        )
    }

    pub(super) fn find_frames(
        &self,
        view: ViewId,
        parent: impl Fn(ViewId) -> Option<ViewId>,
        scanned: &mut usize,
        #[cfg(test)] probe: &mut LookupProbe,
    ) -> Option<(NodesId, Vec<Frame>)> {
        let mut chain = vec![view];
        while let Some(up) = parent(*chain.last().expect("nonempty")) {
            chain.push(up);
        }
        let mut targets = chain.into_iter().rev();
        let mut frames = Vec::new();
        let mut here: &[Child] = &self.children;
        while let Some(target) = targets.next() {
            let n = locate(
                here,
                target,
                &mut frames,
                scanned,
                #[cfg(test)]
                probe,
            )?;
            if target == view {
                return Some((n.node, frames));
            }
            match n.collection() {
                Some(collection) => {
                    let row = collection.row_by_wrapper(targets.next()?)?;
                    frames.push(row.frame.clone());
                    here = &row.roots;
                }
                None => here = &n.children,
            }
        }
        None
    }
}

impl Tree {
    /// Owned row cells with the same disambiguated identity used for retention.
    pub fn state_rows(&self) -> Vec<(String, RowSlots)> {
        fn walk(children: &[Child], path: &str, out: &mut Vec<(String, RowSlots)>) {
            for child in children {
                match child {
                    Child::Node(n) => walk(&n.children, path, out),
                    Child::Region(r) => match &r.active {
                        Active::Arm { roots, frame, .. } => {
                            let name = format!("{path}/{}:arm", r.region.0);
                            if let Some(row) = frame.scope().row {
                                out.push((name.clone(), row));
                            }
                            walk(roots, &name, out);
                        }
                        Active::Rows { rows, .. } => {
                            for row in rows {
                                let name = format!(
                                    "{path}/{}:{}",
                                    r.region.0,
                                    ident(&row.key, row.dup).expect("validated key")
                                );
                                if let Some(slots) = &row.slots {
                                    out.push((name.clone(), slots.clone()));
                                }
                                walk(&row.roots, &name, out);
                            }
                        }
                    },
                }
            }
        }
        let mut out = vec![];
        walk(&self.children, "", &mut out);
        out
    }
}
