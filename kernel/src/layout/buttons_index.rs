//! The inverse of the authored paths used to build button requests.
use super::*;

#[derive(Clone, Default)]
pub(super) struct Index(IdMap<u32, Scope>);

#[derive(Clone)]
struct Scope {
    parent: Option<u32>,
    style: crate::StyleProps,
    props: crate::PropList,
    chooser: bool,
    members: IdSet<NodeId>,
}

impl Scope {
    fn new(arena: &NodeArena, slot: u32) -> Self {
        Self {
            parent: arena.parent(slot),
            style: arena.style(slot).clone(),
            props: arena.props(slot).clone(),
            chooser: arena.alert_state.choosers.contains(slot),
            members: IdSet::default(),
        }
    }

    fn changed(&self, arena: &NodeArena, slot: u32) -> bool {
        self.style != *arena.style(slot)
            || self.props != *arena.props(slot)
            || self.chooser != arena.alert_state.choosers.contains(slot)
    }
}

impl Index {
    #[cold]
    #[inline(never)]
    fn add_path(&mut self, mut slot: Option<u32>, nodes: &[NodeId], arena: &NodeArena) {
        while let Some(at) = slot {
            let scope = self.0.entry(at).or_insert_with(|| Scope::new(arena, at));
            scope.members.extend(nodes.iter().copied());
            slot = scope.parent;
        }
    }

    #[cold]
    #[inline(never)]
    fn remove_path(&mut self, mut slot: Option<u32>, nodes: &[NodeId]) {
        while let Some(at) = slot {
            let scope = self.0.get_mut(&at).expect("indexed button source");
            for node in nodes {
                scope.members.remove(node);
            }
            slot = scope.parent;
            if scope.members.is_empty() {
                self.0.remove(&at);
            }
        }
    }

    pub(super) fn remove(&mut self, node: NodeId, slot: u32) {
        self.remove_path(Some(slot), &[node]);
    }

    pub(super) fn insert(&mut self, node: NodeId, arena: &NodeArena, slot: u32) {
        self.add_path(Some(slot), &[node], arena);
    }

    #[cold]
    #[inline(never)]
    pub(super) fn moved(&mut self, arena: &NodeArena, slot: u32) -> Vec<NodeId> {
        let Some(scope) = self.0.get_mut(&slot) else {
            return Vec::new();
        };
        let new = arena.parent(slot);
        let old = std::mem::replace(&mut scope.parent, new);
        let nodes = scope.members.iter().copied().collect::<Vec<_>>();
        if old != new {
            self.remove_path(old, &nodes);
            self.add_path(new, &nodes, arena);
        }
        nodes
    }

    pub(super) fn has(&self, slot: u32) -> bool {
        self.0.contains_key(&slot)
    }

    pub(super) fn source_changed(&self, arena: &NodeArena, slot: u32) -> bool {
        self.0.get(&slot).is_some_and(|s| s.changed(arena, slot))
    }

    #[inline(never)]
    pub(super) fn observe(&mut self, arena: &NodeArena, slot: u32) -> Option<&IdSet<NodeId>> {
        let scope = self.0.get_mut(&slot).filter(|s| s.changed(arena, slot))?;
        scope.style = arena.style(slot).clone();
        scope.props = arena.props(slot).clone();
        scope.chooser = arena.alert_state.choosers.contains(slot);
        Some(&scope.members)
    }
}
