//! A publication covers receipts after the last published stamp. In flight, no stamp
//! advances. Refusal preserves the retained rows and forces a whole revision. Expired
//! history rebuilds the rows; a failed record never advances coverage.
use crate::*;
use exact_kernel::{paint_order as po, Kernel, NodeKey, PropId};

#[derive(Debug)]
pub(crate) struct Receipts {
    pub snapshot: Snapshot,
    stamp: Option<(u64, u64, u64)>,
    session: u64,
    generation: u32,
    sequence: u64,
    acknowledged: u64,
    flight: bool,
    whole: bool,
    keys: BTreeMap<NodeKey, u32>,
    allocations: BTreeMap<u32, NodeKey>,
    positions: BTreeMap<u32, usize>,
    paint: BTreeMap<u32, (po::Own, bool, bool, usize)>,
    potentials: BTreeMap<u32, po::Potentials>,
    navigation: BTreeMap<u32, (u64, u32, Presentation)>,
    composing: BTreeMap<u32, (u32, u32, String)>,
    sites: bool,
}
impl Receipts {
    pub fn new(session: u64, generation: u32) -> Self {
        Self {
            snapshot: Snapshot::default(),
            stamp: None,
            session,
            generation,
            sequence: 0,
            acknowledged: 0,
            flight: false,
            whole: true,
            keys: BTreeMap::new(),
            allocations: BTreeMap::new(),
            positions: BTreeMap::new(),
            paint: BTreeMap::new(),
            potentials: BTreeMap::new(),
            navigation: BTreeMap::new(),
            composing: BTreeMap::new(),
            sites: false,
        }
    }
    pub fn acknowledge(&mut self, ack: &Acknowledgement) -> Refusal {
        if (ack.session, ack.generation) != (self.session, self.generation) {
            return Err("an acknowledgement from another session; restart that consumer".into());
        }
        if ack.revision == self.acknowledged && self.acknowledged != 0 {
            return Ok(());
        }
        if !self.flight || ack.revision != self.sequence {
            return Err("revision was not published since the acknowledged one; acknowledge the revision presented".into());
        }
        self.acknowledged = ack.revision;
        self.flight = false;
        Ok(())
    }
    pub fn refused(&mut self) {
        self.flight = false;
        self.whole = true;
        self.acknowledged = 0;
    }
    pub fn publish(
        &mut self,
        kernel: &Kernel,
        facts: &Facts,
        composing: &BTreeMap<u32, (u32, u32, String)>,
        reader_changed: bool,
    ) -> Refused<Option<Revision>> {
        if self.flight {
            return Ok(None);
        }
        let stamp = (kernel.incarnation(), kernel.epoch(), kernel.publication_serial());
        let fresh = self.stamp.is_none_or(|s| s.0 != stamp.0 || s.1 > stamp.1 || s.2 > stamp.2);
        let (mut dirty, mut gone) = (Ids::new(), Ids::new());
        let mut rebuild = fresh;
        let mut invalid = Ids::new();
        if let Some(s) = self.stamp.filter(|_| !fresh) {
            match (kernel.receipts_since(s.1), kernel.layouts_since(s.2)) {
                (Some(commits), Some(layouts)) => {
                    for r in commits {
                        for key in &r.display_changed {
                            if let Some(n) = kernel.node_by_key(*key) {
                                ancestors(kernel, n.id, &mut invalid);
                            }
                        }
                        for key in r.destroyed {
                            if let Some(&id) = self.keys.get(&key) {
                                gone.insert(id);
                            }
                        }
                        for key in r.created.into_iter().chain(r.touched) {
                            if let Some(n) = kernel.node_by_key(key) {
                                dirty_commit(kernel, &n, &mut dirty);
                            }
                        }
                    }
                    for key in layouts {
                        if let Some(n) = kernel.node_by_key(key) {
                            dirty.insert(n.id);
                        }
                    }
                }
                _ => rebuild = true,
            }
        }
        if rebuild {
            dirty.extend(kernel.roots());
            gone.extend(self.snapshot.items.keys().copied());
        }
        if reader_changed || facts.site.is_some() || self.sites {
            dirty.extend(self.snapshot.items.keys());
        }
        for (&id, value) in composing.iter().chain(&self.composing) {
            if composing.get(&id) != self.composing.get(&id) || Some(value) != composing.get(&id) {
                dirty.insert(id);
            }
        }
        let roots = kernel.roots();
        let mut todo: Vec<_> = dirty.iter().copied().collect();
        while let Some(id) = todo.pop() {
            let live = kernel.node(id).filter(|_| attached(kernel, id, false));
            match live {
                Some(n) if n.is_inline_run() => {
                    ancestors(kernel, id, &mut invalid);
                    if let Some(p) = n.parent {
                        if dirty.insert(p) {
                            todo.push(p);
                        }
                    }
                    gone.insert(id);
                    dirty.remove(&id);
                }
                Some(n) => {
                    for child in n.children() {
                        if kernel
                            .node(child)
                            .is_some_and(|c| c.parent != self.snapshot.parents.get(&child).copied())
                            && dirty.insert(child)
                        {
                            todo.push(child);
                        }
                    }
                    if rebuild || !self.snapshot.items.contains_key(&id) {
                        for child in n.children() {
                            if dirty.insert(child) {
                                todo.push(child);
                            }
                        }
                    }
                    gone.remove(&id);
                }
                None => {
                    gone.insert(id);
                    dirty.remove(&id);
                }
            }
        }
        // Losing a listing removes a subtree even when its allocations remain alive.
        let mut todo: Vec<_> = gone.iter().copied().collect();
        while let Some(id) = todo.pop() {
            if let Some(item) = self.snapshot.items.get(&id) {
                for &child in &item.children {
                    if !attached(kernel, child, true) && gone.insert(child) {
                        todo.push(child);
                    }
                }
            }
        }
        dirty.retain(|id| !gone.contains(id));
        let mut delta = Tables { roots, ..Tables::default() };
        let mut pack = Pack::<{ !0 }>(Revision::default());
        let authored_inert = !dirty.is_empty() && facts.read_authored_inert(kernel);
        for &id in &dirty {
            let n =
                kernel.node(id).ok_or("a settled node disappeared; publish after the commit")?;
            let item = walk::record_selected(kernel, &n, facts, authored_inert, &mut pack)?;
            pack.item(item)?;
        }
        let (_, items, mut sides) = sides::decode(&pack.0)?;
        delta.items = items;
        let mut lost = Vec::new();
        for i in &delta.items {
            if let Some(old) =
                self.snapshot.items.get(&i.node.node).filter(|o| o.children != i.children)
            {
                let listed: Ids = i.children.iter().copied().collect();
                lost.extend(
                    old.children
                        .iter()
                        .filter(|c| !listed.contains(c) && !attached(kernel, **c, true))
                        .copied(),
                );
            }
        }
        while let Some(id) = lost.pop() {
            if gone.insert(id) {
                if let Some(i) = self.snapshot.items.get(&id) {
                    lost.extend(&i.children);
                }
            }
        }
        for (&id, (g, _, text)) in composing {
            if kernel.node(id).is_some_and(|n| n.key.generation == *g) {
                if let Some((_, value)) = sides.texts.get_mut(&u64::from(id)) {
                    value.clone_from(text);
                }
            }
        }
        for item in delta.items.iter().filter(|_| !rebuild) {
            let id = item.node.node;
            let n = kernel.node(id).unwrap();
            let signature = paint_signature(kernel, id);
            if self.paint.get(&id) != Some(&signature)
                || self.snapshot.items.get(&id).is_none_or(|i| {
                    i.children != item.children || i.node.generation != item.node.generation
                })
            {
                ancestors(kernel, id, &mut invalid);
                if let Some(p) = self.snapshot.parents.get(&id) {
                    ancestors(kernel, *p, &mut invalid);
                }
            }
            // A changed parent frame can alter a child's relative origin without an
            // authored write. Layout's updated candidates include those children.
            if n.parent != self.snapshot.parents.get(&id).copied() {
                if let Some(p) = n.parent {
                    ancestors(kernel, p, &mut invalid);
                }
            }
        }
        for id in &gone {
            if let Some(p) = self.snapshot.parents.get(id) {
                ancestors(kernel, *p, &mut invalid);
            }
        }
        let mut paint_updates = Vec::new();
        if rebuild || !invalid.is_empty() {
            paint_updates = kernel.paint_order_reusing(&mut |id| {
                if rebuild || invalid.contains(&id) {
                    None
                } else {
                    self.potentials.get(&id).copied()
                }
            });
            for &(id, p, _) in &paint_updates {
                let n = kernel.node(id).unwrap();
                if !n.is_root && !n.is_inline_run() && (p.rank != 0 || p.isolated || p.policy) {
                    sides.stacking.insert(
                        u64::from(id),
                        (
                            PaintOrder::new(id, p.rank, p.isolated.into(), p.policy.into()),
                            String::new(),
                        ),
                    );
                }
            }
        }
        let mut candidates = dirty.clone();
        candidates.extend(&gone);
        let paint_ids: Ids =
            paint_updates.iter().map(|p| p.0).chain(gone.iter().copied()).collect();
        let mut positions = BTreeMap::new();
        for item in &delta.items {
            for (at, &id) in item.children.iter().enumerate() {
                positions.insert(id, at);
            }
        }
        for (at, &id) in delta.roots.iter().enumerate() {
            positions.insert(id, at);
        }
        let path = |mut id| {
            let mut out = Vec::new();
            loop {
                out.push(
                    positions.get(&id).or_else(|| self.positions.get(&id)).copied().unwrap_or(0),
                );
                let Some(p) = kernel.node(id).and_then(|n| n.parent) else { break };
                id = p;
            }
            out.reverse();
            out
        };
        let mut navigation = self.navigation.clone();
        for id in &candidates {
            navigation.remove(id);
        }
        let known: Vec<_> = navigation.keys().copied().collect();
        for id in known {
            navigation.remove(&id);
            if attached(kernel, id, false) {
                if let Some(binding) = navigation_binding(kernel, id)? {
                    navigation.insert(id, binding);
                }
            }
        }
        for &id in &dirty {
            if let Some(binding) = navigation_binding(kernel, id)? {
                navigation.insert(id, binding);
            }
        }
        facts.write_entries(
            |visit| {
                navigation
                    .iter()
                    .filter(|(_, binding)| binding.0 == visit && binding.1 != 0)
                    .min_by_key(|(id, _)| path(**id))
                    .map(|(&id, &(_, outlet, p))| (id, outlet, p))
            },
            |entry, url| {
                sides.entries.insert(entry.visit, (entry, url.to_owned()));
                Ok(())
            },
        )?;
        delta.sides = sides;
        let mut old = Sides::default();
        each_side(&mut Subset {
            held: &self.snapshot.sides,
            into: &mut old,
            ids: &candidates,
            paint: &paint_ids,
        });
        let wiped: Ids = gone
            .iter()
            .copied()
            .chain(delta.items.iter().filter_map(|i| {
                self.snapshot
                    .items
                    .get(&i.node.node)
                    .filter(|o| o.node.generation != i.node.generation)
                    .map(|_| i.node.node)
            }))
            .collect();
        let mut removed: Vec<_> =
            wiped.iter().filter_map(|id| self.snapshot.items.get(id)).collect();
        sort_item_paths(&mut removed, &|node| self.path(node));
        let removals = removed
            .iter()
            .map(|i| Removal { key: i.node.key(), table: Table::Node as u32 })
            .collect();
        let mut diff = sides::Diff {
            old: &old,
            new: &delta.sides,
            wiped: &wiped,
            rows: Sides::default(),
            removals,
        };
        each_side(&mut diff);
        let mut changed: Vec<_> = delta
            .items
            .iter()
            .filter(|i| {
                self.snapshot.items.get(&i.node.node) != Some(i)
                    || self.snapshot.parents.get(&i.node.node).copied()
                        != kernel.node(i.node.node).and_then(|n| n.parent)
            })
            .collect();
        sort_item_paths(&mut changed, &path);
        let changed_any = !changed.is_empty()
            || diff.rows != Sides::default()
            || !diff.removals.is_empty()
            || self.snapshot.roots != delta.roots;
        let next = if self.whole || changed_any {
            Some(
                self.sequence
                    .checked_add(1)
                    .ok_or("revision sequence exhausted; restart the session")?,
            )
        } else {
            None
        };
        let header = next.map(|revision| Header {
            session: self.session,
            generation: self.generation,
            revision,
            base: self.acknowledged,
            schema: SCHEMA,
            whole: u32::from(self.whole),
            ..Header::default()
        });
        // Encoding can refuse before any retained state or cursor changes.
        let mut revision = match header.filter(|h| h.whole == 0) {
            Some(h) => Some(encode(h, &delta.roots, &changed, &diff.rows, diff.removals)?),
            None => None,
        };
        // Trusted kernel rows update the producer's snapshot without a second validation or copy.
        for &id in &wiped {
            if let Some(i) = self.snapshot.remove_item(&id) {
                if let Some(key) = self.allocations.remove(&id) {
                    self.keys.remove(&key);
                }
                for c in i.children {
                    self.snapshot.parents.remove(&c);
                }
            }
            self.snapshot.parents.remove(&id);
            self.navigation.remove(&id);
            self.paint.remove(&id);
            self.potentials.remove(&id);
            self.positions.remove(&id);
        }
        for i in delta.items {
            let id = i.node.node;
            let n = kernel.node(id).unwrap();
            self.keys.insert(n.key, id);
            self.allocations.insert(id, n.key);
            self.paint.insert(id, paint_signature(kernel, id));
            if let Some(previous) = self.snapshot.items.get(&id) {
                for c in &previous.children {
                    if self.snapshot.parents.get(c) == Some(&id) {
                        self.snapshot.parents.remove(c);
                    }
                }
            }
            for (at, &c) in i.children.iter().enumerate() {
                self.snapshot.parents.insert(c, id);
                self.positions.insert(c, at);
            }
            self.snapshot.put_item(i);
        }
        for &id in &dirty {
            if let Some(p) = kernel.node(id).and_then(|n| n.parent) {
                self.snapshot.parents.insert(id, p);
            } else {
                self.snapshot.parents.remove(&id);
            }
        }
        each_side(&mut Install {
            held: &mut self.snapshot.sides,
            rows: &delta.sides,
            ids: &candidates,
            paint: &paint_ids,
        });
        self.snapshot.roots = delta.roots;
        for (at, id) in self.snapshot.roots.iter().enumerate() {
            self.snapshot.parents.remove(id);
            self.positions.insert(*id, at);
        }
        self.navigation = navigation;
        for (id, _, p) in paint_updates {
            self.potentials.insert(id, p);
        }
        if let Some(h) = header {
            if h.whole != 0 {
                let mut todo: Vec<_> = self.snapshot.roots.iter().rev().copied().collect();
                let mut items = Vec::new();
                while let Some(id) = todo.pop() {
                    let item = &self.snapshot.items[&id];
                    todo.extend(item.children.iter().rev().copied());
                    items.push(item);
                }
                revision =
                    Some(encode(h, &self.snapshot.roots, &items, &self.snapshot.sides, vec![])?);
            }
            self.snapshot.header = h;
            self.sequence = h.revision;
            self.flight = true;
            self.whole = false;
            self.snapshot.cover();
        }
        self.stamp = Some(stamp);
        self.composing.clone_from(composing);
        self.sites = facts.site.is_some();
        Ok(revision)
    }
    fn path(&self, mut id: u32) -> Vec<usize> {
        let mut path = Vec::new();
        loop {
            path.push(self.positions.get(&id).copied().unwrap_or(0));
            let Some(&p) = self.snapshot.parents.get(&id) else { break };
            id = p;
        }
        path.reverse();
        path
    }
}
#[inline(never)]
fn sort_item_paths(items: &mut [&Item], path: &dyn Fn(u32) -> Vec<usize>) {
    items.sort_by_cached_key(|item| path(item.node.node));
}

fn attached(k: &Kernel, mut id: u32, scene: bool) -> bool {
    while let Some(n) = k.node(id) {
        if scene && n.is_inline_run() {
            return false;
        }
        if n.is_root {
            return true;
        }
        let Some(p) = n.parent else { return false };
        id = p;
    }
    false
}
fn ancestors(k: &Kernel, mut id: u32, ids: &mut Ids) {
    while ids.insert(id) {
        let Some(p) = k.node(id).and_then(|n| n.parent) else { break };
        id = p;
    }
}
fn paint_signature(k: &Kernel, id: u32) -> (po::Own, bool, bool, usize) {
    let n = k.node(id).unwrap();
    let own = po::own_from(po::Facts {
        style: n.style,
        props: n.props,
        kind: n.node_type,
        root: n.is_root,
        parent_display: n.parent.and_then(|p| k.node(p)).map(|n| n.style.display),
        beside_exclusion: false,
        holds_layout_transition: false,
    });
    // Flow and transition rows can change sibling policy without changing own stacking.
    (
        own,
        n.style.wrap_flow == exact_kernel::generated::WrapFlow::Both,
        n.style.mask.has(exact_kernel::StyleId::LayoutTransition),
        n.children().len(),
    )
}
pub(crate) fn navigation_binding(k: &Kernel, id: u32) -> Refused<Option<(u64, u32, Presentation)>> {
    let n = k.node(id).unwrap();
    let Some(visit) = n.props.str(PropId::NavigationKey).and_then(|s| s.parse::<u64>().ok()) else {
        return Ok(None);
    };
    let mut at = n.parent;
    while let Some(p) = at.and_then(|id| k.node(id)) {
        if p.props.contains(PropId::NavigationBack) {
            let spelling = n.props.str(PropId::NavigationPresentation).unwrap_or_default();
            let presentation = Presentation::from_kernel(spelling).ok_or_else(|| format!("presentation {spelling} is not in the scene's table; add it to scene/tables/scene.json"))?;
            return Ok(Some((visit, p.id, presentation)));
        }
        at = p.parent;
    }
    Ok(Some((visit, 0, Presentation::Push)))
}
struct Subset<'a> {
    held: &'a Sides,
    into: &'a mut Sides,
    ids: &'a Ids,
    paint: &'a Ids,
}
impl Visit for Subset<'_> {
    fn side<R: Side>(&mut self) {
        #[cfg(exact_native)]
        if R::TABLE == Table::Covered {
            for header in projected_headers(&self.held.chrome, self.ids) {
                if let Some(row) = self.held.covered.get(&header) {
                    self.into.covered.insert(header, row.clone());
                }
            }
            return;
        }
        if R::BY_NODE {
            for id in if R::TABLE == Table::PaintOrder { self.paint } else { self.ids } {
                if let Some(row) = R::of(self.held).get(&u64::from(*id)) {
                    R::of_mut(self.into).insert(u64::from(*id), row.clone());
                }
            }
        } else {
            R::of_mut(self.into).clone_from(R::of(self.held));
        }
    }
}
struct Install<'a> {
    held: &'a mut Sides,
    rows: &'a Sides,
    ids: &'a Ids,
    paint: &'a Ids,
}
impl Visit for Install<'_> {
    fn side<R: Side>(&mut self) {
        #[cfg(exact_native)]
        if R::TABLE == Table::Covered {
            return;
        } else if R::TABLE == Table::Chrome {
            for header in projected_headers(&self.held.chrome, self.ids) {
                self.held.covered.remove(&header);
            }
            self.held.covered.extend(self.rows.covered.iter().map(|(k, v)| (*k, v.clone())));
        }
        if R::BY_NODE {
            for id in if R::TABLE == Table::PaintOrder { self.paint } else { self.ids } {
                R::of_mut(self.held).remove(&u64::from(*id));
            }
        } else {
            R::of_mut(self.held).clear();
        }
        R::of_mut(self.held).extend(R::of(self.rows).iter().map(|(k, v)| (*k, v.clone())));
    }
}

// A route writes the Covered row of the header it projects.
#[cfg(exact_native)]
fn projected_headers<'a>(chrome: &'a Rows<Chrome>, ids: &'a Ids) -> impl Iterator<Item = u64> + 'a {
    ids.iter()
        .filter_map(|&id| chrome.get(&u64::from(id)))
        .filter(|(row, _)| row.header != 0 && row.bar != 2)
        .map(|(row, _)| u64::from(row.header))
}

#[inline(always)]
fn dirty_commit(_kernel: &Kernel, node: &exact_kernel::NodeRef<'_>, dirty: &mut Ids) {
    dirty.insert(node.id);
    // Structural receipts name the source and destination parents, including on destroy.
    #[cfg(exact_native)]
    {
        #[cfg(test)]
        let mut visits = 0;
        dirty_scroll_routes::<true>(_kernel, node.parent, dirty, || {
            #[cfg(test)]
            {
                visits += 1;
            }
        });
        #[cfg(test)]
        if std::env::var_os("EXACT_TEST_NAVIGATION_SCROLL").is_some() {
            eprintln!("navigation-scroll-ancestor {visits}");
        }
    }
}

#[cfg(exact_native)]
pub(crate) fn dirty_scroll_routes<const SKIP_ABSENT: bool>(
    kernel: &Kernel,
    mut at: Option<u32>,
    dirty: &mut Ids,
    mut visit: impl FnMut(),
) {
    if SKIP_ABSENT && !kernel.has_prop(PropId::NavigationScroll) {
        return;
    }
    while let Some(parent) = at.and_then(|id| kernel.node(id)) {
        visit();
        if parent.props.str(PropId::NavigationScroll).is_some() {
            dirty.insert(parent.id);
        }
        at = parent.parent;
    }
}

impl Receipts {
    pub(super) fn effect_revision(&mut self) -> Refused<Revision> {
        if self.flight || self.whole || self.acknowledged != self.sequence {
            return Err("acknowledge the held scene before publishing its effect".into());
        }
        let revision = crate::producer::effect_revision(&self.snapshot, self.sequence)?;
        self.snapshot.header = revision.header;
        self.sequence = revision.header.revision;
        self.flight = true;
        Ok(revision)
    }
}

#[cfg(exact_native)]
impl Receipts {
    pub(super) fn acknowledged_revision(&self) -> u64 {
        self.acknowledged
    }
}

impl Receipts {
    #[cfg(exact_native)]
    pub(super) fn restart_generation(&mut self, generation: u32) {
        self.generation = generation;
    }
}
