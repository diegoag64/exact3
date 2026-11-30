//! A consumer's copy: the last revision it applied, never a model of its own. It applies a
//! revision whole or not at all; `read.rs` answers from what it applied.
use crate::sides::{decode, Apply};
use crate::*;
use exact_kernel::id::IdMap;

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    /// The last applied revision's header; revision 0 before the first.
    pub header: Header,
    pub(crate) roots: Vec<u32>,
    pub(crate) items: IdMap<u32, Item>,
    /// Each non-root node's parent.
    pub(crate) parents: BTreeMap<u32, u32>,
    pub(crate) sides: Sides,
    /// The content nodes of entries covered by a later entry in their outlet: inert.
    pub(crate) covered: Ids,
    pub(crate) authored_inert: u32,
    pub(crate) modals: Ids,
    /// Side rows copied by general applies in the selected development build.
    #[cfg(any(test, exact_canvas_measure))]
    pub copied_side_rows: usize,
    #[cfg(test)]
    pub(crate) skip_empty_apply: bool,
}

impl Snapshot {
    /// Apply a revision entirely or not at all: a change whose base is the held revision, or
    /// a whole snapshot newer than it.
    pub fn apply(&mut self, r: &Revision) -> Refusal {
        let (h, held, whole) = (&r.header, &self.header, r.header.whole != 0);
        if h.schema != SCHEMA {
            return Err(format!("schema {} is not {SCHEMA}; rebuild the host's readers", h.schema));
        }
        if held.revision == 0 && !whole {
            return Err("a change before any whole snapshot; publish whole first".into());
        }
        if held.revision != 0 && (h.session, h.generation) != (held.session, held.generation) {
            return Err("another session or generation's revision; restart this consumer".into());
        }
        if !(whole || h.base == held.revision) || h.revision <= held.revision {
            let (n, b, at) = (h.revision, h.base, held.revision);
            return Err(format!("revision {n} on base {b} does not follow the held {at}; publish against the last acknowledged"));
        }
        if whole && !r.removals.is_empty() {
            return Err("a whole snapshot removes nothing; send removals in a change".into());
        }
        if let Some(x) = r.removals.iter().find(|x| Table::of(x.table).is_none()) {
            return Err(format!("removes {} from table {}, which the scene does not name; rebuild the host's readers", x.key, x.table));
        }
        let empty_delta = !whole
            && h.roots as usize == self.roots.len()
            && r.children == self.roots
            && r.size() == size_of::<Header>() + size_of_val(r.children.as_slice());
        #[cfg(test)]
        let empty_delta = empty_delta && !self.skip_empty_apply;
        if empty_delta {
            self.header = *h;
            return Ok(());
        }
        let (roots, items, rows) = decode(r)?;
        let gone = self.removed(&r.removals)?;
        self.generations(&items, &gone, whole)?;
        let empty = Snapshot::default();
        let base = if whole { &empty } else { &*self };
        let parents = base.tree(&roots, &items, &gone)?;
        let ids: Ids = items.iter().map(|i| i.node.node).collect();
        let after =
            |n: u32| ids.contains(&n) || (base.items.contains_key(&n) && !gone.contains(&n));
        let (mut held, removals, gone, rows, after) =
            (base.sides.clone(), &r.removals, &gone, &rows, &after);
        #[cfg(any(test, exact_canvas_measure))]
        let copies = crate::sides::count_rows(&held);
        let mut apply = Apply { held: &mut held, rows, removals, gone, after, result: Ok(()) };
        each_side(&mut apply);
        apply.result?;
        let unbound =
            |(e, _): &&(Entry, String)| [e.node, e.outlet].iter().any(|&n| n != 0 && !after(n));
        if let Some((e, _)) = held.entries.values().find(unbound) {
            return Err(format!("entry {} names a node with no record; publish it", e.visit));
        }
        if whole {
            *self = Snapshot::default();
        }
        #[cfg(any(test, exact_canvas_measure))]
        {
            self.copied_side_rows += copies;
        }
        for g in gone {
            self.remove_item(g);
            self.parents.remove(g);
        }
        for item in items {
            self.put_item(item);
        }
        self.parents.extend(parents);
        roots.iter().for_each(|r| _ = self.parents.remove(r));
        (self.roots, self.sides, self.header) = (roots, held, *h);
        self.cover();
        Ok(())
    }

    /// Whether this revision carries any authored inert flags.
    #[inline]
    pub fn has_authored_inert(&self) -> bool {
        self.authored_inert != 0
    }

    /// Whether this revision carries any platform-covered side rows.
    #[inline]
    pub fn has_covered(&self) -> bool {
        #[cfg(exact_native)]
        {
            !Covered::of(&self.sides).is_empty()
        }
        #[cfg(not(exact_native))]
        {
            false
        }
    }

    pub(crate) fn put_item(&mut self, item: Item) {
        let inert = item.node.flags & flag::AUTHOREDINERT != 0;
        let previous = self.items.insert(item.node.node, item);
        let was_inert = previous.is_some_and(|item| item.node.flags & flag::AUTHOREDINERT != 0);
        self.authored_inert = self.authored_inert - u32::from(was_inert) + u32::from(inert);
    }

    pub(crate) fn remove_item(&mut self, id: &u32) -> Option<Item> {
        let previous = self.items.remove(id);
        self.authored_inert -= u32::from(
            previous.as_ref().is_some_and(|item| item.node.flags & flag::AUTHOREDINERT != 0),
        );
        previous
    }

    /// Advance a Canvas-only publication. The producer keeps the held root
    /// identities and sends no scene mutations with the drawing rows.
    #[cfg(exact_apple_canvas)]
    pub fn advance_drawing(&mut self, r: &Revision) -> Refusal {
        let h = &r.header;
        check_header(&self.header, h)?;
        let roots = h.roots as usize;
        if h.whole != 0
            || h.tables != 0
            || h.roots != self.header.roots
            || r.children.len() != roots
            || r.size() != size_of::<Header>() + size_of::<u32>() * roots
        {
            return Err(
                "a drawing-only publication changes the scene; apply its scene rows first".into()
            );
        }
        self.header = *h;
        Ok(())
    }

    /// The nodes a change removes, each held at the generation it names.
    fn removed(&self, removals: &[Removal]) -> Refused<Ids> {
        let mut gone = Ids::new();
        for r in removals.iter().filter(|r| r.table == Table::Node as u32) {
            let (node, generation) = (r.key as u32, (r.key >> 32) as u32);
            let held = self.items.get(&node).is_some_and(|i| i.node.generation == generation);
            if !held || !gone.insert(node) {
                return Err(format!("removes node {node} generation {generation}, which is not held; republish whole"));
            }
        }
        Ok(gone)
    }

    /// A node's generation never goes back. A greater one replaces the held node: a whole
    /// snapshot replaces everything, and a change removes the old node in the same revision.
    fn generations(&self, items: &[Item], gone: &Ids, whole: bool) -> Refusal {
        let holds = |n: &Node| Some((*n, self.items.get(&n.node)?.node.generation));
        for (n, held) in items.iter().filter_map(|i| holds(&i.node)) {
            let (at, removed) = (n.generation, gone.contains(&n.node));
            if at < held || (removed && at == held) {
                return Err(format!("node {} generation {at} is stale against the held {held}; publish from the settled kernel", n.node));
            }
            if at > held && !removed && !whole {
                return Err(format!("node {} generation {at} replaces the held {held} without removing it; remove the old node in the same change", n.node));
            }
        }
        Ok(())
    }

    /// Whether these records leave one tree once applied: every node that exists is listed
    /// exactly once, by a parent or as a root, and reaches a root. Only the nodes whose
    /// listing can change are visited. Each listed node's new parent, if so.
    fn tree(&self, roots: &[u32], items: &[Item], gone: &Ids) -> Refused<BTreeMap<u32, u32>> {
        let mut upserts = BTreeMap::new();
        if let Some(i) = items.iter().find(|i| upserts.insert(i.node.node, *i).is_some()) {
            return Err(format!("node {} has two records in one revision", i.node.node));
        }
        let after =
            |n| upserts.contains_key(&n) || (self.items.contains_key(&n) && !gone.contains(&n));
        let mut listed: BTreeMap<u32, Vec<Option<u32>>> = BTreeMap::new();
        for (&p, i) in &upserts {
            i.children.iter().for_each(|&c| listed.entry(c).or_default().push(Some(p)));
        }
        roots.iter().for_each(|&r| listed.entry(r).or_default().push(None));
        let held = |n: &u32| self.items.get(n).map(|i| i.children.clone()).unwrap_or_default();
        let changed = upserts.keys().chain(gone);
        let touched: Ids = (changed.clone().flat_map(held).chain(changed.copied()))
            .chain(self.roots.iter().chain(listed.keys()).copied())
            .collect();
        let mut parents = BTreeMap::new();
        for &c in &touched {
            let mut by = listed.remove(&c).unwrap_or_default();
            let unchanged = |p: &&u32| !upserts.contains_key(p) && !gone.contains(p);
            by.extend(self.parents.get(&c).filter(unchanged).map(|&p| Some(p)));
            let held =
                self.items.contains_key(&c) && !gone.contains(&c) && !upserts.contains_key(&c);
            let fix = match (after(c), by.as_slice()) {
                (true, [p]) if held && self.parents.get(&c) != p.as_ref() => {
                    "moved to another parent without its record; publish every moved node"
                }
                (true, [Some(p)]) => {
                    parents.insert(c, *p);
                    continue;
                }
                (true, [None]) | (false, []) => continue,
                (true, []) => "has no parent and is not a root; publish every moved node",
                (true, _) => "is listed more than once; publish its old parent and list it once",
                (false, _) => "is listed but has no record; publish it or its parent",
            };
            return Err(format!("node {c} {fix}"));
        }
        let parent = |n| if touched.contains(&n) { parents.get(&n) } else { self.parents.get(&n) };
        for &c in touched.iter().filter(|&&c| after(c)) {
            let (mut at, mut steps) = (c, 0);
            while let Some(&p) = parent(at) {
                (at, steps) = (p, steps + 1);
                if steps > self.items.len() + upserts.len() {
                    return Err(format!("node {c} is its own ancestor; publish one tree"));
                }
            }
        }
        Ok(parents)
    }

    /// In each outlet only the top entry takes input; the content of the others is covered.
    /// When the selected top has no outlet yet, its previous content stays inert until placement.
    pub(crate) fn cover(&mut self) {
        self.modals.clear();
        self.collect_coverage();
    }

    fn collect_coverage(&mut self) {
        self.covered.clear();
        let (mut top, mut outlet) = (BTreeMap::new(), 0);
        #[cfg(exact_native)]
        let tabbed = self.sides.entries.values().any(|(entry, _)| entry.stack().is_some());
        #[cfg(exact_native)]
        let mut pending = false;
        for (e, _) in self.entries() {
            #[cfg(exact_native)]
            if tabbed {
                if e.stack().is_none() {
                    continue;
                }
                pending = e.outlet == 0;
            }
            outlet = coverage_outlet(outlet, e);
            top.insert(outlet, e.stack_order());
        }
        for (entry, _) in self.sides.entries.values().filter(|(entry, _)| entry.node != 0) {
            let order = entry.stack_order();
            let covered = top.get(&entry.outlet) != Some(&order);
            #[cfg(exact_native)]
            let covered = covered || pending || (tabbed && entry.stack().is_none());
            if covered {
                self.covered.insert(entry.node);
            } else if self.authored_inert != 0 && entry.presentation == Presentation::Sheet as u32 {
                self.modals.insert(entry.node);
            }
        }
    }
}

pub(crate) fn coverage_outlet(previous: u32, entry: &Entry) -> u32 {
    if entry.node != 0 || cfg!(exact_native) {
        entry.outlet
    } else {
        previous
    }
}

/// `Snapshot::apply`'s header checks, repeated for the selected product: a shared function
/// changed the code linked into products that present no canvas.
#[cfg(exact_apple_canvas)]
fn check_header(held: &Header, h: &Header) -> Refusal {
    let whole = h.whole != 0;
    if h.schema != SCHEMA {
        return Err(format!("schema {} is not {SCHEMA}; rebuild the host's readers", h.schema));
    }
    if held.revision == 0 && !whole {
        return Err("a change before any whole snapshot; publish whole first".into());
    }
    if held.revision != 0 && (h.session, h.generation) != (held.session, held.generation) {
        return Err("another session or generation's revision; restart this consumer".into());
    }
    if !(whole || h.base == held.revision) || h.revision <= held.revision {
        let (n, b, at) = (h.revision, h.base, held.revision);
        return Err(format!("revision {n} on base {b} does not follow the held {at}; publish against the last acknowledged"));
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn a_retained_modal_seed_disagrees_after_the_sheet_closes() {
    let mut scene = Snapshot::default();
    scene.put_item(Item {
        node: Node { node: 1, flags: flag::AUTHOREDINERT, ..Node::default() },
        children: vec![2],
    });
    scene.put_item(Item { node: Node { node: 2, ..Node::default() }, children: vec![] });
    scene.parents.insert(2, 1);
    scene
        .sides
        .entries
        .insert(1, (Entry::new(1, 2, 1, 0, Presentation::Sheet as u32, 0), String::new()));
    scene.cover();
    assert!(!scene.inert(2), "open modal escapes");
    scene.sides.entries.clear();
    let mut seeded = scene.clone();
    seeded.collect_coverage();
    scene.cover();
    assert!(scene.inert(2), "closed modal inherits");
    assert_ne!(seeded.inert(2), scene.inert(2), "retained modal seed");
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_kernel::{Kernel, NodeType, Offer, Op, PropId};

    #[test]
    fn an_effect_only_apply_copies_no_retained_rows() {
        for rows in [8, 64] {
            let mut kernel = Kernel::with_monospace();
            let children: Vec<_> = (2..=rows + 1).collect();
            let mut ops = vec![Op::CreateView { id: 1, node_type: NodeType::View }];
            for &id in &children {
                ops.extend([
                    Op::CreateView { id, node_type: NodeType::Text },
                    Op::SetProp { id, prop: PropId::Text, value: "Retained".into() },
                ]);
            }
            ops.extend([Op::SetChildren { id: 1, children }, Op::AttachRoot { id: 1 }]);
            kernel.apply(0, 0, &ops).unwrap();
            kernel.compute_layout(1, Offer::definite(300., 500.)).unwrap();
            let mut producer = Producer::new(1, 1).unwrap();
            let initial = producer.publish(&kernel, &Facts::default()).unwrap().unwrap();
            let h = initial.header;
            producer
                .acknowledge(&Acknowledgement::new(h.session, h.revision, h.generation))
                .unwrap();
            let mut consumer = Snapshot::default();
            consumer.apply(&initial).unwrap();
            assert_eq!(consumer.sides.texts.len(), rows as usize);
            let effect = producer.effect_revision().unwrap();
            for skip_empty_apply in [false, true] {
                let mut held = consumer.clone();
                held.skip_empty_apply = skip_empty_apply;
                let start = std::time::Instant::now();
                held.apply(&effect).unwrap();
                let copied = held.copied_side_rows;
                println!(
                    "{rows} retained rows, general apply seed {skip_empty_apply}: {copied} copies in {:?}",
                    start.elapsed()
                );
                assert_eq!(copied == 0, !skip_empty_apply);
                assert_eq!(held.header, effect.header);
                assert_eq!(held.sides.texts, consumer.sides.texts);
            }
        }
    }
}
