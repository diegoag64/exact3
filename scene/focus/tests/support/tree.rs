use exact_scene_focus::{Child, Key, Node, Position, Scope, Snapshot, Target};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Default, PartialEq)]
pub struct Tree {
    pub items: BTreeMap<Key, Item>,
    pub active: Option<Key>,
    pub members: BTreeMap<Key, Vec<Key>>,
    pub unrealized: BTreeMap<Key, Child>,
    pub removed: BTreeMap<Key, Position>,
    pub zero_width: BTreeSet<Key>,
    pub member_positions: BTreeMap<(Key, Key), u32>,
    pub member_owners: BTreeMap<Key, Key>,
}

#[derive(Clone, Default, PartialEq)]
pub struct Item {
    pub node: Node,
    pub children: Vec<Key>,
}

impl Tree {
    pub fn add(&mut self, key: Key, parent: Option<Key>, mut node: Node) {
        node.position = parent.map(|parent| {
            let item = self.items.get_mut(&parent).unwrap();
            let slot = item.children.len().try_into().unwrap();
            item.children.push(key);
            item.node.children += 1;
            Position { parent, slot }
        });
        assert!(self.items.insert(key, Item { node, children: vec![] }).is_none());
    }

    pub fn set_members(&mut self, owner: Key, keys: Vec<Key>) {
        if let Some(old) = self.members.remove(&owner) {
            for key in old {
                self.member_positions.remove(&(owner, key));
                self.member_owners.remove(&key);
            }
        }
        for (slot, &key) in keys.iter().enumerate() {
            assert!(self.member_positions.insert((owner, key), slot as u32).is_none());
            assert!(self.member_owners.insert(key, owner).is_none());
        }
        self.members.insert(owner, keys);
    }

    fn ranks(&self, counts: &Cell<Counts>, seed: Seed) -> BTreeMap<Key, Vec<Key>> {
        fn collect(
            tree: &Tree,
            key: Key,
            scope: Key,
            counts: &Cell<Counts>,
            seed: Seed,
            ranks: &mut BTreeMap<Key, Vec<Key>>,
        ) {
            let mut tally = counts.get();
            tally.prepared += 1;
            counts.set(tally);
            let Some(item) = tree.items.get(&key) else { return };
            let hidden_branch = (item.node.inert && !matches!(seed, Seed::Inert))
                || (item.node.boundary
                    && key != tree.active.unwrap()
                    && !matches!(seed, Seed::Boundary));
            if hidden_branch && !matches!(seed, Seed::PreparePruned) {
                return;
            }
            if item.node.tab_index > 0 {
                ranks.entry(scope).or_default().push(key);
            }
            if item.node.composite.is_some() && !matches!(seed, Seed::Composite) {
                return;
            }
            let scope = if item.node.nested_ranks.is_some() && !matches!(seed, Seed::GlobalRanks) {
                key
            } else {
                scope
            };
            for &child in &item.children {
                collect(tree, child, scope, counts, seed, ranks);
            }
        }

        let mut ranks = BTreeMap::new();
        if let Some(root) = self.active {
            collect(self, root, root, counts, seed, &mut ranks);
        }
        for members in ranks.values_mut() {
            members.sort_by_key(|key| {
                let rank = self.items[key].node.tab_index;
                if matches!(seed, Seed::NarrowRank) {
                    i64::from(rank as i32)
                } else {
                    rank
                }
            });
            if matches!(seed, Seed::Rank) {
                members.reverse();
            }
        }
        ranks
    }
}

pub fn mounted(key: Key) -> Target {
    Target::Mounted(key)
}

pub fn key(target: Target) -> Key {
    match target {
        Target::Mounted(key) => key,
        Target::Realize(address) => panic!("unexpected realization {address:?}"),
    }
}

pub fn control() -> Node {
    Node { focusable: true, ..Node::default() }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub reads: u32,
    pub prepared: u32,
    pub covered_reads: u32,
    pub covered_writes: u32,
    pub covered_copies: u32,
    pub scopes: u32,
}

#[derive(Clone, Copy)]
pub enum Seed {
    None,
    Hidden,
    Inert,
    Disabled,
    Boundary,
    Geometry,
    GlobalRanks,
    Composite,
    PreparePruned,
    SkipVirtual,
    ForgetRemoval,
    #[allow(dead_code)]
    DropAriaDisabled,
    Negative,
    NarrowRank,
    Field,
    Rank,
    Walk,
}

pub struct Reader<'a> {
    pub tree: &'a Tree,
    ranks: BTreeMap<Key, Vec<Key>>,
    positions: BTreeMap<(Key, Key), u32>,
    pub counts: &'a Cell<Counts>,
    pub covered: Option<std::ops::Range<Key>>,
    pub seed: Seed,
}

impl<'a> Reader<'a> {
    pub fn new(tree: &'a Tree, counts: &'a Cell<Counts>) -> Self {
        Self::with_seed(tree, counts, Seed::None)
    }

    pub fn with_seed(tree: &'a Tree, counts: &'a Cell<Counts>, seed: Seed) -> Self {
        let ranks = tree.ranks(counts, seed);
        let positions = ranks
            .iter()
            .flat_map(|(&root, keys)| {
                keys.iter()
                    .enumerate()
                    .map(move |(slot, &key)| ((root, key), slot.try_into().unwrap()))
            })
            .collect();
        Self { tree, ranks, positions, counts, covered: None, seed }
    }

    fn rank_count(&self, root: Key) -> u32 {
        self.ranks.get(&root).map_or(0, |ranks| ranks.len().try_into().unwrap())
    }

    fn read(&self, key: Option<Key>) {
        let mut counts = self.counts.get();
        counts.reads += 1;
        if key.is_some_and(|key| self.covered.as_ref().is_some_and(|range| range.contains(&key))) {
            counts.covered_reads += 1;
        }
        self.counts.set(counts);
    }
}

impl Snapshot for Reader<'_> {
    fn scope(&self) -> Option<Scope> {
        self.read(None);
        if matches!(self.seed, Seed::Walk) {
            for &key in self.tree.items.keys() {
                self.node(key);
            }
        }
        self.tree.active.map(|root| Scope { root, ranks: self.rank_count(root) })
    }

    fn node(&self, key: Key) -> Option<Node> {
        self.read(Some(key));
        let mut node = self.tree.items.get(&key)?.node;
        node.member_of = self.tree.member_owners.get(&key).copied();
        match self.seed {
            Seed::Hidden => node.hidden = false,
            Seed::Inert => node.inert = false,
            Seed::Disabled => node.disabled = false,
            Seed::Boundary => node.boundary = false,
            Seed::Geometry if self.tree.zero_width.contains(&key) => node.hidden = true,
            Seed::Composite => {
                node.composite = None;
                node.member_of = None;
            }
            Seed::GlobalRanks => node.nested_ranks = None,
            Seed::DropAriaDisabled if node.aria_disabled => node.disabled = true,
            Seed::SkipVirtual => {
                node.children -= self.tree.items[&key]
                    .children
                    .iter()
                    .rev()
                    .take_while(|child| self.tree.unrealized.contains_key(child))
                    .count() as u32
            }
            Seed::Negative if node.tab_index < 0 => node.tab_index = 0,
            Seed::Field if node.focusable => node.editable = true,
            _ => {}
        }
        node.nested_ranks = node.nested_ranks.map(|_| self.rank_count(key));
        Some(node)
    }

    fn child(&self, position: Position) -> Option<Child> {
        self.read(Some(position.parent));
        let key = *self.tree.items.get(&position.parent)?.children.get(position.slot as usize)?;
        Some(self.tree.unrealized.get(&key).copied().unwrap_or(Child::Mounted(key)))
    }

    fn ranked(&self, scope: Scope, slot: u32) -> Option<Key> {
        self.read(None);
        self.ranks.get(&scope.root)?.get(slot as usize).copied()
    }

    fn rank_position(&self, scope: Scope, key: Key) -> Option<u32> {
        self.read(Some(key));
        self.positions.get(&(scope.root, key)).copied()
    }

    fn member(&self, group: Key, slot: u32) -> Option<Key> {
        self.read(Some(group));
        self.tree.members.get(&group)?.get(slot as usize).copied()
    }

    fn member_position(&self, group: Key, key: Key) -> Option<u32> {
        self.read(Some(group));
        self.tree.member_positions.get(&(group, key)).copied()
    }

    fn role_member(&self, owner: Key, slot: u32) -> Option<Key> {
        self.member(owner, slot)
    }

    fn role_member_position(&self, owner: Key, key: Key) -> Option<u32> {
        self.member_position(owner, key)
    }

    fn removed_position(&self, key: Key) -> Option<Position> {
        self.read(Some(key));
        if matches!(self.seed, Seed::ForgetRemoval) {
            return None;
        }
        self.tree.removed.get(&key).copied()
    }
}
