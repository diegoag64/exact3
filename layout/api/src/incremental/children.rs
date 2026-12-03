//! A solver may resume the placements it proved independent in its last layout.
//! The bookmark owns no fragment. The accepted observation must still own that
//! exact answer, and the new question must have the same canonical space.
use super::ObservedNode;
use crate::pages::Pages;
use crate::*;
use std::collections::BTreeSet;

pub(crate) struct Bookmark {
    pub fragment: FragmentId,
    pub serial: u64,
    first: usize,
    end: usize,
    pub overlays: BTreeSet<usize>,
}

/// A job's bookmarks by box: none until a solver keeps a finished layout.
/// The table is behind a trait object made only where one is kept, so a job
/// whose solvers keep none links none of the table's code. It is the page table every
/// job already holds for its boxes, a bookmark held apart from its slot: a job that
/// keeps bookmarks links one more instance of it and no second kind of table, and the
/// table is freed a bookmark and an overlay a step.
#[derive(Default)]
pub(crate) struct Bookmarks(Option<Box<dyn Marks>>);

trait Marks {
    fn get(&self, node: &NodeKey) -> Option<&Bookmark>;
    fn get_mut(&mut self, node: &NodeKey) -> Option<&mut Bookmark>;
    fn insert(&mut self, node: NodeKey, mark: Bookmark) -> Option<Bookmark>;
    fn overlay(&mut self, node: &NodeKey, child: usize);
    fn remove(&mut self, node: &NodeKey) -> Option<Bookmark>;
    fn retire(self: Box<Self>, arena: &FragmentArena);
    fn is_empty(&self) -> bool;
}
impl Marks for Pages<Box<Bookmark>> {
    fn get(&self, node: &NodeKey) -> Option<&Bookmark> {
        self.find(node).map(|mark| &**mark)
    }
    fn get_mut(&mut self, node: &NodeKey) -> Option<&mut Bookmark> {
        self.find_mut(node).map(|mark| &mut **mark)
    }
    fn insert(&mut self, node: NodeKey, mark: Bookmark) -> Option<Bookmark> {
        Pages::insert(self, node, Box::new(mark)).map(|old| *old)
    }
    fn overlay(&mut self, node: &NodeKey, child: usize) {
        if let Some(mark) = self.find_mut(node) {
            mark.overlays.insert(child);
        }
    }
    fn remove(&mut self, node: &NodeKey) -> Option<Bookmark> {
        Pages::remove(self, node).map(|mark| *mark)
    }
    fn retire(self: Box<Self>, arena: &FragmentArena) {
        let mut table = *self;
        if !Pages::is_empty(&table) {
            arena.retire_steps(
                std::iter::from_fn(move || table.pop()).flat_map(|mark| {
                    std::iter::once(()).chain(mark.overlays.into_iter().map(drop))
                }),
            );
        }
    }
    fn is_empty(&self) -> bool {
        Pages::is_empty(self)
    }
}

impl Bookmarks {
    pub fn get(&self, node: &NodeKey) -> Option<&Bookmark> {
        self.0.as_ref()?.get(node)
    }
    pub fn get_mut(&mut self, node: &NodeKey) -> Option<&mut Bookmark> {
        self.0.as_mut()?.get_mut(node)
    }
    /// Only a solver that keeps a layout reaches this: it makes the table.
    fn insert(&mut self, arena: &FragmentArena, node: NodeKey, mark: Bookmark) {
        if let Some(old) = self
            .0
            .get_or_insert_with(|| Box::<Pages<Box<Bookmark>>>::default())
            .insert(node, mark)
        {
            arena.retire_values(old.overlays);
        }
    }
    /// The child at `child` of `node` holds a patched layout.
    pub fn overlay(&mut self, node: &NodeKey, child: usize) {
        if let Some(table) = &mut self.0 {
            table.overlay(node, child)
        }
    }
    pub fn remove(&mut self, arena: &FragmentArena, node: &NodeKey) {
        if let Some(mark) = self.0.as_mut().and_then(|table| table.remove(node)) {
            arena.retire_values(mark.overlays)
        }
    }
    pub fn clear(&mut self, arena: &FragmentArena) {
        if let Some(table) = self.0.take() {
            table.retire(arena)
        }
    }
    pub fn is_empty(&self) -> bool {
        self.0.as_ref().is_none_or(|table| table.is_empty())
    }
}

impl Bookmark {
    pub fn new(fragment: FragmentId, serial: u64) -> Self {
        Self {
            fragment,
            serial,
            first: usize::MAX,
            end: 0,
            overlays: BTreeSet::new(),
        }
    }
    pub fn changed(&mut self, first: usize, end: usize) {
        self.first = self.first.min(first);
        self.end = self.end.max(end);
    }
}

pub struct ChildResume<'a> {
    pub tree: &'a dyn LayoutTree,
    pub arena: &'a FragmentArena,
    pub node: NodeKey,
    pub children: ChildList,
    /// The unchanged prefix, and the end of the edited range in the new list.
    pub first: usize,
    pub end: usize,
}

/// A completed child layout can be kept when its solver proved independence.
pub struct CompletedChildren<'a> {
    arena: &'a FragmentArena,
    bookmarks: &'a mut Bookmarks,
    node: NodeKey,
    fragment: FragmentId,
    serial: u64,
}
impl CompletedChildren<'_> {
    pub fn keep(self) {
        self.bookmarks.insert(
            self.arena,
            self.node,
            Bookmark::new(self.fragment, self.serial),
        );
    }
}

impl crate::job::ActiveFrame {
    pub(crate) fn finished_children(
        &self,
        bookmarks: &mut Bookmarks,
        arena: &FragmentArena,
        fragment: FragmentId,
    ) {
        if self.run_serial != 0 {
            self.solver.finished_children(CompletedChildren {
                arena,
                bookmarks,
                node: self.node,
                fragment,
                serial: self.run_serial,
            });
        }
    }
}

pub struct ChildAnswers<'a> {
    pub(crate) serial: u64,
    pub(crate) caches: &'a crate::pages::Pages<Box<crate::NodeCache>>,
}
impl StepContext<'_> {
    /// The layout the same run accepted from this child, if its inputs still
    /// stand. The solver proves its own offer independent of the other rows.
    pub fn previous_child(&self, child: NodeKey) -> Option<FragmentId> {
        let prior = self.prior.as_ref()?;
        let obs = prior.caches.observation(&child)?;
        if obs.parent != Some(self.node)
            || obs.parent_run != prior.serial
            || obs.has_patched_descendant
            || obs.ineligible
            || obs.standing != 0
        {
            return None;
        }
        let id = obs.accepted?;
        (self.arena.get(id).key.1 == self.tree.epoch(child)).then_some(id)
    }
}

/// The last independent run. Only a solver that resumes prepares its placements.
pub struct SavedChildren<'a> {
    tree: &'a dyn LayoutTree,
    state: &'a crate::job::JobState,
    mark: &'a Bookmark,
    node: NodeKey,
    space: SpaceId,
}

impl SavedChildren<'_> {
    pub fn placements(&self) -> Option<ChildResume<'_>> {
        let node = self.node;
        let space = self.space;
        let mark = self.mark;
        let obs = self.state.caches.observation(&node)?;
        if obs.accepted != Some(mark.fragment)
            || obs.run_serial != mark.serial
            || self.state.arena.get(mark.fragment).key.0 != space
            || mark.first == usize::MAX
        {
            return None;
        }
        let len = self.tree.children(node).len();
        let first = mark.first.min(len);
        let end = mark.end.min(len);
        let old = self.state.arena.get(mark.fragment);
        let mut updates = Vec::new();
        let suffix = if len == old.children.len() { end } else { len };
        let retained = mark
            .overlays
            .range(..first)
            .chain(mark.overlays.range(suffix..len));
        for &i in retained {
            let placed = *old.children.get(i)?;
            let key = self.tree.children(node)[i];
            if self.state.arena.get(placed.fragment).node != key {
                return None;
            }
            let current = self.state.patched_live.get(&key).map(|p| p.0).or_else(|| {
                self.state
                    .caches
                    .observation(&key)
                    .filter(|obs| obs.parent == Some(node) && obs.parent_run == mark.serial)
                    .and_then(|obs| obs.accepted)
            });
            if let Some(fragment) = current {
                updates.push((i, PlacedChild { fragment, ..placed }));
            }
        }
        Some(ChildResume {
            tree: self.tree,
            arena: &self.state.arena,
            node,
            children: old.children.with_updates(updates),
            first,
            end,
        })
    }
}

impl<T: LayoutTree> LayoutJob<T> {
    pub(crate) fn resume_children(
        &self,
        frame: &mut dyn SolverFrame,
        node: NodeKey,
        space: SpaceId,
    ) -> Option<u64> {
        let mark = self.state.bookmarks.get(&node)?;
        let saved = SavedChildren {
            tree: &self.tree,
            state: &self.state,
            mark,
            node,
            space,
        };
        frame.resume(&saved).then_some(mark.serial)
    }
}
impl ObservedNode {
    // Descendants record the questions of the accepted layout. An answer at
    // another width can change even when the accepted layout's answer holds.
    fn covers_descendants(&self) -> bool {
        !self.ineligible
            && (self.questions.len() <= 1
                || self.questions.iter().all(|(_, answer)| match answer {
                    super::ObservedAnswer::Layout { fragment, .. } => {
                        Some(*fragment) == self.accepted
                    }
                    _ => true,
                }))
    }
}
impl LayoutJob {
    /// Whether a box's recorded questions are those of the layout now accepted: each
    /// box from its parent to the root last ran when the accepted run of the box above
    /// asked it. A box answered from its cache with another fragment takes a serial no
    /// child holds, and the boxes below its children were not visited: only the walk
    /// to the root finds that their questions belong to a layout no longer accepted.
    pub(super) fn asked_by_accepted_layout<'a>(
        &'a self,
        mut node: NodeKey,
        mut obs: &'a ObservedNode,
        isolating: bool,
    ) -> bool {
        loop {
            match self.asked_above(node, obs, isolating) {
                Ok(above) => (node, obs) = above,
                Err(asked) => return asked,
            }
        }
    }

    /// That walk for a box a revalidation would isolate, a charge for each `LEVELS`
    /// levels of it.
    pub(super) async fn isolates(&self, mut node: NodeKey, slices: &LayoutCheckpoints) -> bool {
        let Some(mut obs) = self.state.caches.observation(&node) else {
            return false;
        };
        let mut walked = 0;
        loop {
            match self.asked_above(node, obs, true) {
                Ok(above) => (node, obs) = above,
                Err(asked) => return asked,
            }
            walked += 1;
            if walked % super::LEVELS == 0 {
                slices.charge().await;
            }
        }
    }

    /// One level of the walk: the box above `node` and its record, where `node` last
    /// ran when the accepted run of that box asked it, or the walk's answer where it
    /// ends.
    fn asked_above<'a>(
        &'a self,
        node: NodeKey,
        obs: &'a ObservedNode,
        isolating: bool,
    ) -> Result<(NodeKey, &'a ObservedNode), bool> {
        let Some(parent) = obs.parent else {
            return Err(self.state.accepted_roots.contains_key(&node));
        };
        if isolating && !obs.covers_descendants() {
            return Err(false);
        }
        let Some(above) = self.state.caches.observation(&parent) else {
            return Err(false);
        };
        if !self.tree.contains(parent)
            || (self.tree.epoch(parent) != obs.parent_epoch
                && !(obs.parent_run != 0
                    && above.accepted.is_some_and(|id| {
                        self.state.arena.get(id).key.1 == self.tree.epoch(parent)
                    })))
            || above.run_serial != obs.parent_run
        {
            return Err(false);
        }
        Ok((parent, above))
    }

    // A containing block can ask a positioned descendant directly. Only a
    // change of tree parent severs the moved box's link to its previous caller.
    pub(super) fn forget_parent_run(&mut self, node: NodeKey) {
        if self.state.caches.observation(&node).is_some() {
            self.save_observed_for_txn(node);
            let obs = self.state.caches.observation_mut(&node).unwrap();
            obs.parent = None;
            obs.parent_run = 0;
        }
    }

    /// The first measured leaf adds the available block size to each ancestor's
    /// canonical space. Recover the full offer from the nearest unchanged parent.
    pub(crate) fn changed_leaf_membership(&mut self, mut child: NodeKey, added: bool) {
        while let Some(p) = self.tree.parent(child) {
            self.child_changed(child);
            self.touch_local_with_undo(p);
            self.state.txn.mark_dirty(p);
            if self.tree.deps(p).available_block != u64::from(added) {
                break;
            }
            child = p;
        }
    }

    pub(crate) fn child_changed(&mut self, child: NodeKey) {
        if self.state.bookmarks.is_empty() {
            return;
        }
        if let Some(parent) = self.tree.parent(child) {
            if let Some(mark) = self.state.bookmarks.get_mut(&parent) {
                let i = self.tree.child_index(child).unwrap();
                mark.changed(i, i + 1);
            }
        }
    }
}
