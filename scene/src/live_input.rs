//! Live target admission uses committed kernel records and sparse navigation bindings.
use crate::read::{input_read, takes};
use crate::{flag, kind_of, Entry, Facts, Ids, Snapshot, Target, Text};
use exact_kernel::{Kernel, NodeKey, NodeRef, PropId};
use std::collections::{BTreeMap, BTreeSet};

/// The reads made by one admission, over its held and live records.
#[doc(hidden)]
pub struct InputReader<'a> {
    held: &'a Snapshot,
    kernel: &'a exact_kernel::Kernel,
    facts: &'a Facts<'a>,
}

#[doc(hidden)]
pub struct InputNode {
    pub id: u32,
    pub root: bool,
    pub inline: bool,
    pub lists_children: bool,
    pub parent: Option<u32>,
}

impl Snapshot {
    #[doc(hidden)]
    pub fn admission<'a>(&'a self, kernel: &'a Kernel, facts: &'a Facts<'a>) -> InputReader<'a> {
        InputReader { held: self, kernel, facts }
    }
}

impl InputReader<'_> {
    fn mount(node: exact_kernel::NodeRef<'_>) -> InputNode {
        InputNode {
            id: node.id,
            root: node.is_root,
            inline: node.is_inline_run(),
            lists_children: lists_children(&node),
            parent: node.parent,
        }
    }

    pub(crate) fn node(&self, id: u32) -> Option<InputNode> {
        self.read(|| self.kernel.node(id).map(Self::mount))
    }

    pub(crate) fn target(&self, target: Target, flags: bool) -> Option<InputNode> {
        #[cfg(debug_assertions)]
        if self.seed() == crate::walk::InputSeed::ReadArena {
            for slot in self.kernel.arena().iter_live() {
                std::hint::black_box(self.node(self.kernel.arena().local_id(slot)));
            }
        }
        let node = self.read(|| self.kernel.node(target.node))?;
        (node.key.generation == target.generation && (!flags || self.takes_live(&node)))
            .then(|| Self::mount(node))
    }

    fn takes_live(&self, node: &exact_kernel::NodeRef<'_>) -> bool {
        use exact_kernel::{ControlKind, PropId};

        let Some(kind) = kind_of(node.node_type, ControlKind::of(node.node_type, node.props))
        else {
            return false;
        };
        let mut flags = kind.flags();
        if node.props.bool(PropId::Disabled) == Some(true) {
            flags |= flag::DISABLED;
        }
        #[cfg(exact_native)]
        {
            use exact_kernel::{RowValue, StyleId};

            if node.props.link().is_some() {
                flags |= flag::PRESSABLE | flag::FOCUSABLE;
            }
            match node.props.bool(PropId::Focusable) {
                Some(true) => flags |= flag::FOCUSABLE,
                Some(false) => flags &= !flag::FOCUSABLE,
                None => {}
            }
            if let Some(input_flags) = self.facts.input_flags {
                flags |= self.read(|| input_flags(node, flags));
            }
            if !matches!(
                self.read(|| node.computed(StyleId::PointerEvents)),
                RowValue::Enum("auto")
            ) {
                return false;
            }
        }
        takes(flags)
    }

    pub(crate) fn read<T>(&self, read: impl FnOnce() -> T) -> T {
        input_read(Some(self.facts), read)
    }

    pub(crate) fn ordered<T>(&self, len: usize, read: impl FnOnce() -> T) -> T {
        input_ordered(Some(self.facts), len, read)
    }

    pub(crate) fn visits(&self) -> impl ExactSizeIterator<Item = u64> + '_ {
        self.facts.visits.iter().map(|(visit, _)| self.read(|| *visit))
    }

    #[cfg(exact_native)]
    pub(crate) fn selection(&self) -> Option<impl Iterator<Item = (u64, (u32, usize))> + '_> {
        self.facts.presented.map(|stack| {
            stack
                .visits
                .iter()
                .enumerate()
                .rev()
                .map(move |(order, &visit)| self.read(|| (visit, (stack.route, order))))
        })
    }

    #[cfg(debug_assertions)]
    pub(crate) fn seed(&self) -> crate::walk::InputSeed {
        self.facts.input_seed
    }

    pub fn revision(&self) -> u64 {
        self.read(|| self.held.header.revision)
    }

    pub fn held_generation(&self, node: u32) -> Option<u32> {
        self.read(|| self.held.item(node).map(|item| item.node.generation))
    }

    pub fn held_text(&self, node: u32) -> Option<&str> {
        self.read(|| self.held.row::<Text>(node).map(|(_, text)| text.as_str()))
    }

    pub fn resolve(&self, target: &Target) -> crate::Refused<u32> {
        self.held.resolve_reading(target, Some(self.facts))
    }
}

fn input_ordered<T>(facts: Option<&Facts>, _len: usize, read: impl FnOnce() -> T) -> T {
    #[cfg(debug_assertions)]
    if let Some(work) = facts.and_then(|facts| facts.work) {
        let probes = 1 + _len.saturating_add(1).ilog2() as usize;
        work.update(|[visits, records, text]| [visits + probes, records, text]);
    }
    #[cfg(not(debug_assertions))]
    let _ = facts;
    read()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LiveInput {
    Press,
    Text,
    Observation,
}

/// Publication evidence available when a host refreshes its live input reader.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub enum AdmissionCheck {
    Committed,
    Published { all_records: bool },
    Walked { publishable: bool },
}

/// A routed host supplies the live navigation projection through its selected binding reader.
pub trait LiveCoverage: std::fmt::Debug {
    fn retain(
        &mut self,
        kernel: &Kernel,
        facts: &Facts,
        since: Option<u64>,
        check: AdmissionCheck,
    ) -> bool;
    fn permits(&self, reader: &InputReader, node: InputNode) -> bool;
    #[cfg(exact_native)]
    fn visit_binding(&self, visit: u64) -> Option<(u32, u32)>;
}

/// The scene's binding candidates and covered roots at a settled kernel commit.
/// This state advances independently of whether the producer can publish a revision.
#[derive(Debug, Default)]
pub struct InputBindings {
    records_publish: bool,
    tracks_navigation: bool,
    candidates: BTreeMap<NodeKey, Candidate>,
    dependencies: BTreeMap<NodeKey, Dependency>,
    roots: Vec<NodeKey>,
    visits: BTreeMap<u64, VisitBindings>,
    detached: BTreeMap<NodeKey, BTreeSet<NodeKey>>,
    #[cfg(exact_native)]
    headers: BTreeMap<u32, usize>,
    #[cfg(exact_native)]
    names: BTreeMap<String, BTreeSet<NodeKey>>,
}

type VisitBindings = BTreeMap<(Vec<usize>, NodeKey), (u32, u32)>;

#[derive(Debug, Default)]
struct Candidate {
    dependencies: BTreeSet<NodeKey>,
    visit: Option<u64>,
    order: Vec<(NodeKey, usize)>,
    detached: Option<NodeKey>,
    #[cfg(exact_native)]
    header: Option<u32>,
    #[cfg(exact_native)]
    header_nodes: BTreeSet<NodeKey>,
    #[cfg(exact_native)]
    names: BTreeSet<String>,
}

// The binding-relevant fields of one receipt key, shared by its dependents.
#[derive(Debug)]
struct Dependency {
    candidates: BTreeSet<NodeKey>,
    children: Vec<u32>,
    placement: Placement,
    visit: Option<u64>,
    #[cfg(exact_native)]
    id: Option<String>,
    #[cfg(exact_native)]
    header: Option<HeaderInputs>,
}

#[derive(Debug, PartialEq, Eq)]
struct Placement {
    parent: Option<u32>,
    root: bool,
    inline: bool,
    outlet: bool,
}

impl Placement {
    fn of(node: &NodeRef<'_>) -> Self {
        Self {
            parent: node.parent,
            root: node.is_root,
            inline: node.is_inline_run(),
            outlet: node.props.contains(PropId::NavigationBack),
        }
    }
}

impl Dependency {
    fn new(kernel: &Kernel, n: &NodeRef<'_>) -> Self {
        Self {
            candidates: BTreeSet::new(),
            children: kernel.arena().children(n.key.index).to_vec(),
            placement: Placement::of(n),
            visit: visit(n),
            #[cfg(exact_native)]
            id: n.props.str(PropId::Id).map(str::to_owned),
            #[cfg(exact_native)]
            header: None,
        }
    }

    fn changed(&mut self, kernel: &Kernel, n: &NodeRef<'_>, _facts: &Facts, layout: bool) -> bool {
        let placement = Placement::of(n);
        let mut changed = placement != self.placement;
        self.placement = placement;
        if layout {
            let children = kernel.arena().children(n.key.index);
            if self.children != children {
                self.children.clear();
                self.children.extend_from_slice(children);
                changed = true;
            }
        }
        #[cfg(exact_native)]
        if let Some(header) = self.header.as_mut() {
            changed |= header.update(kernel, n, _facts);
        }
        changed
    }
}

#[cfg(exact_native)]
#[derive(Debug, PartialEq)]
struct HeaderInputs {
    flags: u32,
    props: [Option<String>; HeaderInputs::PROPS.len()],
}

#[cfg(exact_native)]
impl HeaderInputs {
    const PROPS: [PropId; 5] = [
        PropId::Id,
        PropId::NavigationBack,
        PropId::NavigationBar,
        PropId::Commandfor,
        PropId::Popovertarget,
    ];

    fn flags(kernel: &Kernel, n: &NodeRef<'_>, facts: &Facts) -> u32 {
        exact_kernel::bars::fact::of(
            &n.facts(),
            facts.pressed.is_some_and(|pressed| pressed(n.id)),
            exact_kernel::Invocation::of(kernel, n).is_some_and(|i| i.opens()),
            None,
        )
    }

    fn new(kernel: &Kernel, n: &NodeRef<'_>, facts: &Facts) -> Self {
        Self {
            flags: Self::flags(kernel, n, facts),
            props: Self::PROPS.map(|prop| n.props.str(prop).map(str::to_owned)),
        }
    }

    fn update(&mut self, kernel: &Kernel, n: &NodeRef<'_>, facts: &Facts) -> bool {
        let flags = Self::flags(kernel, n, facts);
        if flags == self.flags
            && Self::PROPS
                .into_iter()
                .zip(&self.props)
                .all(|(prop, old)| n.props.str(prop) == old.as_deref())
        {
            return false;
        }
        *self = Self::new(kernel, n, facts);
        true
    }
}

fn remove<K: Ord + Clone, V: Ord>(map: &mut BTreeMap<K, BTreeSet<V>>, key: &K, value: &V) {
    if let std::collections::btree_map::Entry::Occupied(mut row) = map.entry(key.clone()) {
        if row.get_mut().remove(value) && row.get().is_empty() {
            row.remove();
        }
    }
}

impl InputBindings {
    fn refresh_bindings(&mut self, kernel: &Kernel, facts: &Facts, since: Option<u64>) {
        let arena = kernel.arena();
        let navigation = (kernel.has_prop(PropId::NavigationBack)
            && kernel.has_prop(PropId::NavigationKey))
            || (cfg!(exact_native)
                && [PropId::NavigationKey, PropId::NavigationBar, PropId::NavigationScroll]
                    .into_iter()
                    .any(|prop| kernel.has_prop(prop)));
        if !navigation {
            if self.tracks_navigation {
                *self = Self::default();
            }
            return;
        }
        let since = since.filter(|_| self.tracks_navigation);
        #[cfg(debug_assertions)]
        let since = since.filter(|_| facts.input_seed != crate::walk::InputSeed::RebuildBindings);
        let mut dirty = BTreeSet::new();
        if let Some(receipts) = since.and_then(|epoch| kernel.receipts_since(epoch)) {
            let mut layout = false;
            for receipt in receipts {
                layout |= receipt.layout_invalidated;
                for key in receipt
                    .destroyed
                    .into_iter()
                    .chain(receipt.created)
                    .chain(receipt.touched)
                    .chain(receipt.renewed)
                {
                    let node = kernel.node_by_key(key);
                    let candidate = node.as_ref().is_some_and(candidate_node);
                    let retained = self.candidates.contains_key(&key);
                    let mut changed = candidate != retained;
                    #[cfg(exact_native)]
                    let mut name_changed = true;
                    if let Some(watched) = self.dependencies.get_mut(&key) {
                        let dependency_changed = node.as_ref().is_none_or(|n| {
                            let current = visit(n);
                            changed |= current != watched.visit;
                            watched.visit = current;
                            #[cfg(exact_native)]
                            {
                                let id = n.props.str(PropId::Id);
                                name_changed = id != watched.id.as_deref();
                                if name_changed {
                                    watched.id = id.map(str::to_owned);
                                }
                            }
                            watched.changed(kernel, n, facts, receipt.layout_invalidated)
                        });
                        if dependency_changed {
                            dirty.extend(&watched.candidates);
                        }
                        changed |= dependency_changed;
                    }
                    if changed && (candidate || retained) {
                        dirty.insert(key);
                    }
                    #[cfg(exact_native)]
                    if name_changed {
                        if let Some(watched) = node
                            .and_then(|n| n.props.str(PropId::Id))
                            .and_then(|name| self.names.get(name))
                        {
                            dirty.extend(watched);
                        }
                    }
                }
            }
            if layout {
                let current = arena.roots().iter().map(|&slot| arena.key(slot));
                for (rank, root) in self.roots.iter().enumerate() {
                    let now = arena.roots().get(rank).map(|&slot| arena.key(slot));
                    if now.as_ref() != Some(root) {
                        if let Some(watched) = self.dependencies.get(root) {
                            dirty.extend(&watched.candidates);
                        }
                    }
                }
                self.roots.clear();
                self.roots.extend(current);
            }
            // A receipt names the changed parent. A previously detached child can
            // acquire that parent without appearing as a touched node itself.
            for (&top, keys) in &self.detached {
                facts.count_input();
                if kernel.node_by_key(top).is_some_and(|node| node.parent.is_some()) {
                    dirty.extend(keys);
                }
            }
        } else {
            *self = Self::default();
            dirty.extend(arena.iter_live().filter_map(|slot| {
                let key = arena.key(slot);
                kernel.node_by_key(key).as_ref().filter(|n| candidate_node(n)).map(|_| key)
            }));
            self.roots.extend(arena.roots().iter().map(|&slot| arena.key(slot)));
        }
        for key in dirty {
            self.replace(kernel, key, facts);
        }
        self.tracks_navigation = true;
    }

    fn replace(&mut self, kernel: &Kernel, key: NodeKey, facts: &Facts) {
        let mut previous_order = Vec::new();
        if let Some(old) = self.candidates.remove(&key) {
            previous_order = old.order;
            for dependency in old.dependencies {
                if let std::collections::btree_map::Entry::Occupied(mut row) =
                    self.dependencies.entry(dependency)
                {
                    row.get_mut().candidates.remove(&key);
                    if row.get().candidates.is_empty() {
                        row.remove();
                    }
                }
            }
            if let Some(top) = old.detached {
                remove(&mut self.detached, &top, &key);
            }
            if let Some(visit) = old.visit {
                let mut row = match self.visits.entry(visit) {
                    std::collections::btree_map::Entry::Occupied(row) => row,
                    _ => unreachable!("retained visit has a binding"),
                };
                row.get_mut().remove(&(ranks(&previous_order), key));
                if row.get().is_empty() {
                    row.remove();
                }
            }
            #[cfg(exact_native)]
            {
                if let Some(header) = old.header {
                    let count = self.headers.get_mut(&header).expect("retained header");
                    *count -= 1;
                    if *count == 0 {
                        self.headers.remove(&header);
                    }
                }
                for name in old.names {
                    remove(&mut self.names, &name, &key);
                }
            }
        }
        let Some(n) = kernel.node_by_key(key).filter(candidate_node) else { return };
        facts.count_input();
        let mut next = Candidate::default();
        let attachment = attached_outlet(kernel, n, &mut next.dependencies);
        if let Err(Some(top)) = attachment {
            next.detached = Some(top);
            self.detached.entry(top).or_default().insert(key);
        }
        if let Ok(outlet) = attachment {
            next.visit = visit(&n).filter(|_| outlet != 0);
            if let Some(visit) = next.visit {
                next.order = order_path(kernel, n, &previous_order, facts);
                self.visits
                    .entry(visit)
                    .or_default()
                    .insert((ranks(&next.order), key), (n.id, outlet));
            }
            #[cfg(exact_native)]
            {
                next.header_nodes.insert(key);
                next.header = covered_header(kernel, &n, facts, &mut next);
                if let Some(header) = next.header {
                    *self.headers.entry(header).or_default() += 1;
                }
                for name in &next.names {
                    self.names.entry(name.clone()).or_default().insert(key);
                }
            }
        }
        for &dependency in &next.dependencies {
            let Some(node) = kernel.node_by_key(dependency) else { continue };
            let row = self
                .dependencies
                .entry(dependency)
                .or_insert_with(|| Dependency::new(kernel, &node));
            row.candidates.insert(key);
            #[cfg(exact_native)]
            if row.header.is_none() && next.header_nodes.contains(&dependency) {
                row.header = Some(HeaderInputs::new(kernel, &node, facts));
            }
        }
        self.candidates.insert(key, next);
    }
}

fn ranks(path: &[(NodeKey, usize)]) -> Vec<usize> {
    path.iter().map(|&(_, rank)| rank).collect()
}

impl LiveCoverage for InputBindings {
    fn retain(
        &mut self,
        kernel: &Kernel,
        facts: &Facts,
        since: Option<u64>,
        check: AdmissionCheck,
    ) -> bool {
        let (records_publish, publishable) = match check {
            AdmissionCheck::Published { all_records } => {
                // A whole revision has already validated every listed record.
                let local = !cfg!(exact_native) || !kernel.has_prop(PropId::AccessibilityRole);
                (all_records && local, true)
            }
            AdmissionCheck::Committed | AdmissionCheck::Walked { .. } => {
                let records = admission_records_publish(
                    kernel,
                    facts,
                    since.filter(|_| self.records_publish),
                );
                let publishable = match check {
                    AdmissionCheck::Walked { publishable } => publishable,
                    _ => {
                        records
                            || crate::walk::walk(kernel, facts)
                                .and_then(|tables| crate::Producer::new(1, 1)?.walked(tables))
                                .is_ok()
                    }
                };
                (records, publishable)
            }
        };
        self.refresh_bindings(kernel, facts, since);
        self.records_publish = records_publish;
        publishable
    }

    #[cfg(exact_native)]
    fn visit_binding(&self, visit: u64) -> Option<(u32, u32)> {
        self.visits.get(&visit)?.first_key_value().map(|(_, &entry)| entry)
    }

    fn permits(&self, reader: &InputReader, node: InputNode) -> bool {
        let covered = (reader.visits().len() != 0).then(|| self.covered(reader));
        attached(reader, node, |id| {
            #[cfg(exact_native)]
            if reader.ordered(self.headers.len(), || self.headers.contains_key(&id)) {
                return true;
            }
            covered.as_ref().is_some_and(|rows| reader.ordered(rows.len(), || rows.contains(&id)))
        })
    }
}

impl InputBindings {
    fn covered(&self, reader: &InputReader) -> Ids {
        #[cfg(exact_native)]
        let selection = reader.selection();
        #[cfg(exact_native)]
        let tabbed = selection.is_some();
        #[cfg(exact_native)]
        let selected = selection.into_iter().flatten().fold(BTreeMap::new(), |mut visits, row| {
            reader.ordered(visits.len(), || visits.insert(row.0, row.1));
            visits
        });
        let rows = reader.visits().enumerate().map(|(order, visit)| {
            let (node, outlet) = reader
                .ordered(self.visits.len(), || self.visits.get(&visit))
                .and_then(|rows| reader.ordered(rows.len(), || rows.first_key_value()))
                .map(|(_, &entry)| entry)
                .unwrap_or_default();
            let entry = Entry::new(visit, node, outlet, order as u32, 0, 0);
            #[cfg(exact_native)]
            let entry = if tabbed {
                let (presented_stack, order) = reader
                    .ordered(selected.len(), || selected.get(&visit))
                    .copied()
                    .unwrap_or_default();
                Entry { presented_stack, order: order as u32, ..entry }
            } else {
                entry
            };
            entry
        });
        let mut covered = Ids::new();
        for node in covered_entries(rows, Some(reader.facts)) {
            reader.ordered(covered.len(), || covered.insert(node));
        }
        covered
    }
}

struct ValidateInputRecord;
impl crate::Sink for ValidateInputRecord {
    const TABLES: u32 = !0;
    fn roots(&mut self, _: Vec<u32>) -> crate::Refusal {
        Ok(())
    }
    fn item(&mut self, _: crate::Item) -> crate::Refusal {
        Ok(())
    }
    fn row<R: crate::Side>(&mut self, _: R, _: String) -> crate::Refusal {
        Ok(())
    }
}

/// Validate the changed records with the scene writer. A failed local check or a
/// row that depends on another branch requires the complete publication oracle.
fn admission_records_publish(kernel: &Kernel, facts: &Facts, since: Option<u64>) -> bool {
    #[cfg(exact_native)]
    if [PropId::Commandfor, PropId::NavigationScroll, PropId::Popover, PropId::AlertPart]
        .into_iter()
        .any(|prop| kernel.has_prop(prop))
    {
        return false;
    }

    let quiet = Facts {
        #[cfg(debug_assertions)]
        work: None,
        ..*facts
    };
    let mut valid = |key| {
        let Some(node) = kernel.node_by_key(key) else { return true };
        #[cfg(debug_assertions)]
        if let Some(work) = facts.work {
            work.update(|[reads, records, text]| [reads, records + 1, text]);
        }
        // An inline or detached node can gain a record on a later commit
        // whose receipt only names its old and new parents.
        #[cfg(exact_native)]
        if node.props.str(PropId::SemanticTag) == Some("dialog")
            || node.props.str(PropId::AccessibilityRole) == Some("alertdialog")
        {
            return false;
        }
        let presentation = node.props.str(PropId::NavigationPresentation).unwrap_or_default();
        lists_children(&node)
            && crate::Presentation::from_kernel(presentation).is_some()
            && crate::walk::record_node(kernel, &node, &quiet, &mut ValidateInputRecord).is_ok()
    };
    match since.and_then(|epoch| kernel.receipts_since(epoch)) {
        Some(mut receipts) => {
            receipts.all(|r| r.created.into_iter().chain(r.touched).all(&mut valid))
        }
        None => kernel.arena().iter_live().map(|slot| kernel.arena().key(slot)).all(valid),
    }
}

fn candidate_node(n: &NodeRef<'_>) -> bool {
    visit(n).is_some()
        || (cfg!(exact_native)
            && [PropId::NavigationKey, PropId::NavigationBar, PropId::NavigationScroll]
                .into_iter()
                .any(|id| n.props.contains(id)))
}

fn visit(n: &NodeRef<'_>) -> Option<u64> {
    n.props.str(PropId::NavigationKey)?.parse().ok()
}

#[cfg(exact_native)]
fn covered_header(
    kernel: &Kernel,
    route: &NodeRef<'_>,
    facts: &Facts,
    next: &mut Candidate,
) -> Option<u32> {
    use exact_kernel::{bars, Invocation};
    use std::cell::RefCell;

    struct Header<'a> {
        kernel: &'a Kernel,
        route: u32,
        back: Option<&'a str>,
        facts: &'a Facts<'a>,
        next: RefCell<&'a mut Candidate>,
    }
    impl bars::Tree for Header<'_> {
        type Node = u32;

        fn facts(&self, id: u32) -> u32 {
            self.facts.count_input();
            let Some(node) = self.kernel.node(id) else { return 0 };
            let mut next = self.next.borrow_mut();
            next.dependencies.insert(node.key);
            next.header_nodes.insert(node.key);
            for name in [PropId::Commandfor, PropId::Popovertarget]
                .into_iter()
                .filter_map(|prop| node.props.str(prop))
                .filter(|name| !name.is_empty())
            {
                next.names.insert(name.to_owned());
                for target in self.kernel.find_by_id(name) {
                    next.dependencies.insert(target);
                    next.header_nodes.insert(target);
                }
            }
            let opens = Invocation::of(self.kernel, &node).is_some_and(|i| i.opens());
            bars::fact::of(
                &node.facts(),
                self.facts.pressed.is_some_and(|pressed| pressed(id)),
                opens,
                self.back,
            )
        }

        fn children(&self, id: u32) -> Vec<u32> {
            self.kernel
                .node(id)
                .into_iter()
                .flat_map(|n| n.child_nodes())
                .take(if id == self.route { 1 } else { usize::MAX })
                .map(|child| {
                    self.facts.count_input();
                    child.id
                })
                .collect()
        }
    }
    let mode = route.props.str(PropId::NavigationBar).unwrap_or("auto");
    if !matches!(mode, "auto" | "transparent") || !lists_children(route) {
        return None;
    }
    let tree = Header {
        kernel,
        route: route.id,
        back: route.props.str(PropId::NavigationBack),
        facts,
        next: RefCell::new(next),
    };
    bars::header_bar(&tree, route.id, true).map(|shape| shape.header)
}

/// Inline runs and metadata's children have no separate scene record.
pub(crate) fn lists_children(n: &NodeRef<'_>) -> bool {
    !(cfg!(exact_scene_admission) && n.node_type.is_metadata())
}

fn attached_outlet<'a>(
    kernel: &'a Kernel,
    mut n: NodeRef<'a>,
    dependencies: &mut BTreeSet<NodeKey>,
) -> Result<u32, Option<NodeKey>> {
    let mut outlet = 0;
    loop {
        dependencies.insert(n.key);
        if n.is_root {
            return Ok(outlet);
        }
        let parent = n.parent.and_then(|id| kernel.node(id)).ok_or(Some(n.key))?;
        dependencies.insert(parent.key);
        if n.is_inline_run() || !lists_children(&parent) {
            return Err(None);
        }
        if outlet == 0 && parent.props.contains(PropId::NavigationBack) {
            outlet = parent.id;
        }
        n = parent;
    }
}

fn order_path(
    kernel: &Kernel,
    node: NodeRef<'_>,
    previous: &[(NodeKey, usize)],
    facts: &Facts,
) -> Vec<(NodeKey, usize)> {
    let arena = kernel.arena();
    let mut path = Vec::new();
    let mut at = Some(node.key.index);
    let mut old = previous.iter().rev();
    while let Some(slot) = at {
        let key = arena.key(slot);
        at = arena.parent(slot);
        let siblings = at.map_or_else(|| arena.roots(), |parent| arena.children(parent));
        facts.count_input();
        let index = match old.next() {
            Some(&(before, index)) if key == before && siblings.get(index) == Some(&slot) => index,
            _ => siblings
                .iter()
                .inspect(|_| facts.count_input())
                .position(|&id| id == slot)
                .expect("attached binding has an ordinal"),
        };
        path.push((key, index));
    }
    path.reverse();
    path
}

fn covered_entries<'a>(
    rows: impl Iterator<Item = Entry>,
    facts: Option<&'a Facts<'a>>,
) -> impl Iterator<Item = u32> + 'a {
    use crate::snapshot::coverage_outlet;

    let rows: Vec<_> = rows.collect();
    let mut top = BTreeMap::<u32, u32>::new();
    #[cfg(exact_native)]
    let mut selected_top: Option<(u32, u64, u32)> = None;
    #[cfg(exact_native)]
    let mut active_top = BTreeMap::<u32, u32>::new();
    let mut outlet = 0;
    for row in &rows {
        #[cfg(exact_native)]
        if row.stack().is_some() {
            selected_top = selected_top.max(Some((row.order, row.visit, row.outlet)));
            let len = active_top.len();
            input_ordered(facts, len, || {
                active_top
                    .entry(row.outlet)
                    .and_modify(|order| *order = (*order).max(row.order))
                    .or_insert(row.order);
            });
        }
        outlet = coverage_outlet(outlet, row);
        let len = top.len();
        input_ordered(facts, len, || {
            top.entry(outlet)
                .and_modify(|order| *order = (*order).max(row.order))
                .or_insert(row.order);
        });
    }
    #[cfg(exact_native)]
    if selected_top.is_some() {
        top = active_top;
    }
    rows.into_iter().filter_map(move |row| {
        let covered = input_ordered(facts, top.len(), || top.get(&row.outlet)) != Some(&row.order);
        #[cfg(exact_native)]
        let covered = covered
            || selected_top.is_some_and(|(_, _, outlet)| outlet == 0 || row.stack().is_none());
        (row.node != 0 && covered).then_some(row.node)
    })
}

#[cfg(all(exact_native, test))]
mod tests {
    use super::*;
    use crate::{Item, Kind, Node, Producer, Tables};

    #[test]
    fn an_unbound_visit_leaves_other_outlets_live_and_an_explicit_pending_entry_covers() {
        for (pending_outlet, covered) in [(0, false), (9, true)] {
            let rows =
                vec![Entry::new(1, 1, 9, 1, 0, 0), Entry::new(2, 0, pending_outlet, 2, 0, 0)];
            let mut tables = Tables {
                roots: vec![9],
                items: [(9, vec![1]), (1, vec![])]
                    .into_iter()
                    .map(|(node, children)| Item {
                        node: Node {
                            node,
                            generation: 1,
                            kind: Kind::Box as u32,
                            ..Node::default()
                        },
                        children,
                    })
                    .collect(),
                ..Tables::default()
            };
            for &row in &rows {
                tables.sides.entries.insert(row.visit, (row, String::new()));
            }
            let mut walk = Producer::new(1, 1).unwrap();
            walk.walked(tables).unwrap();
            assert_eq!(walk.snapshot().inert(1), covered, "pending outlet {pending_outlet}");
            assert_eq!(
                covered_entries(rows.into_iter(), None).any(|node| node == 1),
                covered,
                "pending outlet {pending_outlet}"
            );
        }
    }
}

/// Read the target and its ancestors in the current commit.
pub fn live_target(
    reader: &InputReader,
    target: Target,
    input: LiveInput,
    bindings: Option<&dyn LiveCoverage>,
) -> bool {
    let shown = input != LiveInput::Observation;
    #[cfg(debug_assertions)]
    let seed = reader.seed();
    let flags = shown;
    #[cfg(debug_assertions)]
    let flags = flags
        && !matches!(
            seed,
            crate::walk::InputSeed::IgnoreFlags | crate::walk::InputSeed::AdmitAttached
        );
    let Some(n) = reader.target(target, flags) else { return false };
    #[cfg(debug_assertions)]
    if seed == crate::walk::InputSeed::IgnoreAncestry {
        return n.root || n.parent.is_some();
    }

    #[cfg(debug_assertions)]
    let bindings = bindings.filter(|_| {
        !matches!(
            seed,
            crate::walk::InputSeed::IgnoreCoverage | crate::walk::InputSeed::AdmitAttached
        )
    });
    if let Some(bindings) = bindings.filter(|_| shown) {
        return bindings.permits(reader, n);
    }
    attached(reader, n, |_| false)
}

#[inline]
fn attached(reader: &InputReader, mut n: InputNode, covered: impl Fn(u32) -> bool) -> bool {
    loop {
        if covered(n.id) {
            return false;
        }
        if n.root {
            return true;
        }
        if n.inline {
            return false;
        }
        let Some(parent) = n.parent.and_then(|id| reader.node(id)) else { return false };
        if !parent.lists_children {
            return false;
        }
        n = parent;
    }
}
