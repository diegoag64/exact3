//! Portable viewport feedback and runner-owned geometric edge events.
use super::*;
use crate::compare::{equivalent, equivalent_all};
use crate::instance::collection::{
    AnchorCorrection, CollectionFeedback, CollectionFill, CollectionSnapshot, ListAxis,
};

type CollectionFeedbackInputs<Rows> = (ListAxis, u64, u64, f64, Rows);

pub(super) type FeedbackTransaction<D> = fn(
    &mut Runner<D>,
    &'static crate::instance::ListLinks,
    CollectionFeedback,
    CollectionFill,
    Advanced,
) -> Result<Advanced, RunnerError>;

/// The scroll feedback entry selected by a lists row for this data source.
#[doc(hidden)]
pub struct ListFeedbackEntry<D: DataSource>(pub(super) FeedbackTransaction<D>);

impl<D: DataSource> ListFeedbackEntry<D> {
    pub const LINKED: Self = Self(Runner::collection_feedback_turn);
}

impl<D: DataSource> Runner<D> {
    /// Mounted collection metadata for a host's post-commit layout/measurement.
    pub fn collections(&self) -> Vec<CollectionSnapshot> {
        self.tree
            .as_ref()
            .map(Tree::collections)
            .unwrap_or_default()
    }
    /// Each mounted list's view, data generation and axis ([`Tree::collection_data`]).
    pub fn collection_data(&self) -> Vec<(ViewId, u64, bool)> {
        self.tree
            .as_ref()
            .map(Tree::collection_data)
            .unwrap_or_default()
    }
    /// One list's entry of [`Runner::collections`].
    pub fn collection(&self, view: ViewId) -> Option<CollectionSnapshot> {
        self.tree.as_ref().and_then(|tree| tree.collection(view))
    }
    /// Metadata and the wrappers for a collection report.
    ///
    /// A bounds report can identify a descendant and carries the total height.
    /// Other reports identify the collection itself and carry an extent of zero.
    /// Row wrappers are returned in mounted order.
    pub fn collection_feedback_inputs(
        &self,
        view: ViewId,
        bounds: bool,
    ) -> Option<CollectionFeedbackInputs<impl ExactSizeIterator<Item = (ViewId, u64)> + '_>> {
        let lists = self.links.lists?;
        let arena = bounds.then(|| self.kernel.arena());
        let (collection, extent) = (lists.scroll_collection)(self.tree.as_ref()?, view, arena)?;
        let (axis, revision, sequence, rows) = collection.scroll_feedback_inputs();
        Some((axis, revision, sequence, extent, rows))
    }
    /// The committed correction and whether every mounted row is measured.
    pub fn collection_scroll_settlement(
        &self,
        view: ViewId,
    ) -> Option<(Option<AnchorCorrection>, bool)> {
        let collection = self
            .links
            .lists?
            .mounted_collection(self.tree.as_ref()?, view)?;
        Some(collection.scroll_settlement())
    }
    /// The committed roots in layout order.
    pub fn layout_inputs(&mut self) -> (&[ViewId], &mut Kernel) {
        (
            self.tree.as_ref().map_or(&[], Tree::layout_roots),
            &mut self.kernel,
        )
    }
    /// [`Tree::collection_mounted`].
    pub fn collection_mounted(&self, view: ViewId, out: &mut Vec<(ViewId, u64)>) {
        out.clear();
        if let Some(tree) = &self.tree {
            tree.collection_mounted(view, out);
        }
    }
    /// [`Runner::collections`] with only each list's first mounted row
    /// ([`Tree::collections_shallow`]).
    pub fn collections_shallow(&self) -> Vec<CollectionSnapshot> {
        self.tree
            .as_ref()
            .map(Tree::collections_shallow)
            .unwrap_or_default()
    }
    /// Bound borrowed traversal and count all collections/rows before copying
    /// numeric host snapshots. No keys, records or action frames are captured.
    pub fn collections_bounded(
        &self,
        max_collections: usize,
        max_rows: usize,
        max_traversal: usize,
        max_json_bytes: usize,
    ) -> Result<Vec<CollectionSnapshot>, &'static str> {
        match &self.tree {
            Some(tree) => {
                tree.collections_bounded(max_collections, max_rows, max_traversal, max_json_bytes)
            }
            None => Ok(Vec::new()),
        }
    }
    /// Compact numeric metadata for existing JSON batch envelopes, without
    /// serde: `[]` where the artifact doesn't link lists (LLP 1047.000 §9).
    pub fn collections_json(&self) -> String {
        match (self.links.lists, &self.tree) {
            (Some(lists), Some(tree)) => (lists.collections_json)(tree),
            _ => "[]".to_string(),
        }
    }
    /// Every outer list's kept inner positions (LLP 1070 §4.2), for `state`.
    pub fn kept_positions_json(&self) -> String {
        match (self.links.lists, &self.tree) {
            (Some(lists), Some(tree)) => (lists.kept_json)(tree),
            _ => "[]".to_string(),
        }
    }
    /// Decode the common numeric LE protocol before touching state.
    pub fn collection_feedback_bytes(&mut self, bytes: &[u8]) -> Result<Advanced, RunnerError> {
        let (feedback, fill) = CollectionFeedback::decode_with_fill(bytes).map_err(|_| {
            RunnerError::Instance(InstanceError::Collection(
                "malformed collection feedback".into(),
            ))
        })?;
        self.collection_feedback_filled(feedback, fill)
    }
    /// [`Runner::collection_feedback_filled`] with no limit and no motion.
    pub fn collection_feedback(
        &mut self,
        feedback: CollectionFeedback,
    ) -> Result<Advanced, RunnerError> {
        self.collection_feedback_filled(feedback, CollectionFill::default())
    }
    /// Update the addressed window and release transferred focus/interaction pins
    /// in other collections in the same commit, then dispatch each edge at most
    /// once. Start precedes end; any action state change defers end until settled.
    /// Pre-commit errors return Err; an edge refusal accompanies the
    /// committed receipts in Advanced.error. Hosts must consume both. No timers
    /// advance. Without an edge handler, no resources or keys are evaluated.
    #[inline(never)]
    pub fn collection_feedback_filled(
        &mut self,
        feedback: CollectionFeedback,
        fill: CollectionFill,
    ) -> Result<Advanced, RunnerError> {
        if feedback.validate().is_err()
            || !fill.velocity.is_finite()
            || fill
                .view_offset
                .is_some_and(|n| !n.is_finite() || n.abs() > f32::MAX as f64)
        {
            return Err(RunnerError::Instance(InstanceError::Collection(
                "invalid collection feedback".into(),
            )));
        }
        let result = Advanced {
            receipts: Vec::new(),
            now_ms: self.now_ms,
            error: None,
            stopped_on_request: false,
            needs_apply: false,
        };
        let (Some(lists), Some(transact)) = (self.links.lists, self.list_feedback) else {
            // A report that reaches no list did no instance work.
            if let Some(tree) = &mut self.tree {
                tree.last_work = Default::default();
            }
            return Ok(result);
        };
        transact(self, lists, feedback, fill, result)
    }

    #[inline(never)]
    fn collection_feedback_turn(
        &mut self,
        lists: &'static crate::instance::ListLinks,
        feedback: CollectionFeedback,
        fill: CollectionFill,
        mut result: Advanced,
    ) -> Result<Advanced, RunnerError> {
        let view = feedback.view;
        let mut tree = self.tree.take().expect("booted");
        let mut ids = std::mem::take(&mut self.ids);
        // A report is its own transaction: refused, the lists are as they were.
        let mut turn = self.spare_turn.take().unwrap_or_default();
        ids.mark(&mut turn);
        let (turn, updated) = {
            let cell_margins = |view| super::collection::cell_margins(&self.kernel, view);
            let scroll_margin = |view| scroll_margin(&self.kernel, view);
            let scroll_padding = |view| scroll_padding(&self.kernel, view);
            let mut update = Update::new(self.env(&[], &[]), &self.sites, &mut ids);
            update.fonts = Some(self.fonts.clone());
            update.reuse = self.reuse;
            #[cfg(test)]
            {
                update.refusal_fault = self.refusal_fault.clone();
            }
            update.scroll_padding = Some(&scroll_padding);
            update.scroll_margin = Some(&scroll_margin);
            if self.kernel.arena().env().cell_spaces {
                update.cell_margins = Some(&cell_margins);
            }
            update.turn = Some(turn);
            let result = (lists.feedback)(&mut tree, &mut update, feedback, fill);
            let turn = update.turn.take().expect("given");
            let result = result.map(|changed| {
                (
                    changed,
                    update.ops,
                    update.surfaces,
                    update.notes,
                    update.renewed,
                    update.shown,
                    update.refused,
                )
            });
            (turn, result)
        };
        self.tree = Some(tree);
        self.ids = ids;
        let ((changed, edge), ops, surfaces) = match updated {
            Ok((changed, ops, surfaces, notes, renewed, shown, refused)) => {
                self.notes = notes;
                self.renewed = renewed;
                self.shown.extend(shown);
                for (list, why) in refused {
                    self.record_refusal(&list, why);
                }
                (changed, ops, surfaces)
            }
            Err(error) => {
                self.end_turn(turn, false);
                return Err(error.into());
            }
        };
        // A row that showed with animations waiting on it is a commit of its
        // own when the report changed nothing else (LLP 1055 D13).
        let revealed = self
            .shown
            .revealed
            .iter()
            .any(|v| self.kernel.is_awaiting(*v));
        if changed || !ops.is_empty() || revealed {
            match self.apply(ops) {
                Ok(receipt) => {
                    self.publish_surfaces(surfaces);
                    result.receipts.push(Timed {
                        at_ms: self.now_ms,
                        receipt,
                    });
                }
                Err(error) => {
                    self.end_turn(turn, false);
                    return Err(error);
                }
            }
        }
        self.end_turn(turn, true);
        // @ref LLP 1010 — a list on a route its stack keeps covered (a deep
        // link's root, a feed under a thread) is hidden and inert: its edge
        // waits, armed, for the route to show, so nothing is asked for a
        // screen the reader has not seen (`release_held_edges`).
        let edge = match edge {
            Some(edges) if self.inactive(view) => {
                let tree = self.tree.as_mut().expect("booted");
                tree.rearm_collection_edge(view, edges.first);
                if !self.held_edges.contains(&view) {
                    self.held_edges.push(view);
                    let name = if edges.first == EventKind::Reachstart {
                        "reachstart"
                    } else {
                        "reachend"
                    };
                    self.log(format!(
                        "{name} view {view} waits: its list is on a covered route; it is offered when the route shows"
                    ));
                }
                None
            }
            edge => edge,
        };
        if let Some(edges) = edge {
            let mut end_after_noop = edges.end_after_noop;
            for (position, event) in [edges.first, EventKind::Reachend].into_iter().enumerate() {
                if position == 1
                    && (!end_after_noop
                        || !self
                            .tree
                            .as_mut()
                            .expect("booted")
                            .take_collection_end(view))
                {
                    break;
                }
                // Geometry can keep arriving while an async answer is retained.
                // Do not let that old answer supersede the first edge's request.
                if event == EventKind::Reachend
                    && self.deferred_edges.iter().any(|(v, _)| *v == view)
                {
                    self.tree
                        .as_mut()
                        .expect("booted")
                        .rearm_collection_edge(view, event);
                    break;
                }
                let first_ticket = self.next_ticket;
                match self.arrived(|r| r.dispatch_edge(view, event)) {
                    Ok((receipt, changed)) => {
                        result.receipts.push(Timed {
                            at_ms: self.now_ms,
                            receipt,
                        });
                        if position == 0 && edges.end_after_noop && changed {
                            end_after_noop = false;
                            let targets = self
                                .pending
                                .iter()
                                .filter(|p| p.ticket >= first_ticket)
                                .map(|p| p.target)
                                .collect();
                            self.deferred_edges.retain(|(v, _)| *v != view);
                            self.deferred_edges.push((view, targets));
                            if let Err(error) = self.wake_deferred_edges() {
                                result.error = Some(error);
                                break;
                            }
                        }
                    }
                    Err(error) => {
                        if let Some(tree) = self.tree.as_mut() {
                            tree.rearm_collection_edge(view, event);
                        }
                        result.error = Some(error);
                        break;
                    }
                }
            }
        }
        result.now_ms = self.now_ms;
        Ok(result)
    }
    /// List `view`'s port is at `offset` (from its first row, as a report's):
    /// the rows mounted out of the port that now show stop holding what
    /// waits for them (LLP 1055 D13), in a commit of their own. No report:
    /// the window and its rows stay the last report's, for a host that
    /// waits for more travel before its next one.
    pub fn collection_shown(&mut self, view: ViewId, offset: f64) -> Result<Advanced, RunnerError> {
        let mut result = Advanced {
            receipts: Vec::new(),
            now_ms: self.now_ms,
            error: None,
            stopped_on_request: false,
            needs_apply: false,
        };
        if !offset.is_finite() {
            return Ok(result);
        }
        let mut tree = self.tree.take().expect("booted");
        let mut ids = std::mem::take(&mut self.ids);
        let shown = {
            let mut update = Update::new(self.env(&[], &[]), &self.sites, &mut ids);
            update.fonts = Some(self.fonts.clone());
            tree.show_collection(&mut update, view, offset);
            update.shown
        };
        self.tree = Some(tree);
        self.ids = ids;
        self.shown.extend(shown);
        if (self.shown.revealed.iter()).any(|v| self.kernel.is_awaiting(*v)) {
            match self.apply(Vec::new()) {
                Ok(receipt) => result.receipts.push(Timed {
                    at_ms: self.now_ms,
                    receipt,
                }),
                Err(error) => {
                    return Err(error);
                }
            }
        }
        Ok(result)
    }
    /// After an ordinary commit: a list whose edge waited under a covered
    /// route asks its host for a report once the route shows, which offers
    /// the edge it reaches then.
    pub(super) fn release_held_edges(&mut self) -> Result<(), RunnerError> {
        let Some(lists) = self.links.lists else {
            return Ok(());
        };
        for view in std::mem::take(&mut self.held_edges) {
            let tree = self.tree.as_ref().expect("booted");
            if lists.mounted_collection(tree, view).is_none() {
                continue;
            }
            if self.inactive(view) {
                self.held_edges.push(view);
            } else {
                self.tree
                    .as_mut()
                    .expect("booted")
                    .wake_collection_edge(view)?;
                #[cfg(test)]
                self.refusal_checkpoint("held_edge")?;
            }
        }
        Ok(())
    }
    /// Called once per ordinary commit, after settlement. Follow targets across
    /// continuation tickets, discard unmounted owners, and wake each ready edge
    /// once. Feedback-only commits never replenish this work.
    pub(super) fn wake_deferred_edges(&mut self) -> Result<(), RunnerError> {
        let Some(lists) = self.links.lists else {
            return Ok(());
        };
        let tree = self.tree.as_mut().expect("booted");
        for (view, targets) in std::mem::take(&mut self.deferred_edges) {
            if lists.mounted_collection(tree, view).is_none() {
                continue;
            }
            if self.pending.iter().any(|p| targets.contains(&p.target)) {
                self.deferred_edges.push((view, targets));
            } else {
                tree.wake_collection_edge(view)?;
                #[cfg(test)]
                crate::instance::RefusalFault::check(&self.refusal_fault, "deferred_edge")?;
            }
        }
        Ok(())
    }
}

/// Capture immutable state around an edge action, never around offset-only
/// feedback. Shared values compare by identity first, so a no-op never scans
/// the contents of a resident answer. New values still compare semantically.
pub(super) struct EdgeState {
    slots: Vec<Value>,
    resources: Vec<Option<ResourceState>>,
    rows: Vec<(RowSlots, std::collections::BTreeMap<u32, Value>)>,
    pending: Vec<(Target, u64)>,
    ticket: u64,
    store: u64,
    commands: usize,
}
impl EdgeState {
    pub(super) fn capture<D: DataSource>(r: &Runner<D>, frames: &[Frame]) -> Self {
        Self {
            slots: r.slots.clone(),
            resources: r.resources.iter().map(|row| row.state.clone()).collect(),
            rows: frames
                .iter()
                .filter_map(|f| f.row.as_ref())
                .map(|row| (row.clone(), row.borrow().clone()))
                .collect(),
            pending: r.pending.iter().map(|p| (p.target, p.ticket)).collect(),
            ticket: r.next_ticket,
            store: r.store.revision(),
            commands: r.commands.len(),
        }
    }
    pub(super) fn changed<D: DataSource>(&self, r: &Runner<D>) -> bool {
        self.ticket != r.next_ticket
            || self.store != r.store.revision()
            || self.commands != r.commands.len()
            || !self
                .pending
                .iter()
                .copied()
                .eq(r.pending.iter().map(|p| (p.target, p.ticket)))
            || !equivalent_all(&self.slots, &r.slots)
            || self
                .resources
                .iter()
                .zip(r.resources.iter().map(|row| &row.state))
                .any(|(a, b)| match (a, b) {
                    (None, None) => false,
                    (Some(a), Some(b)) => {
                        !equivalent_all(&a.args, &b.args)
                            || !crate::held::Held::equivalent(&a.value, &b.value)
                    }
                    _ => true,
                })
            || self.rows.iter().any(|(row, old)| {
                let now = row.borrow();
                old.len() != now.len()
                    || old
                        .iter()
                        .zip(now.iter())
                        .any(|((ak, av), (bk, bv))| ak != bk || !equivalent(av, bv))
            })
    }
}

impl<D: DataSource> Runner<D> {
    /// After a batch applies (LLP 1055 D13): the views it renewed, taken.
    pub(super) fn settle_shown(
        &mut self,
        shown: crate::instance::collection::shown::RowsShown,
        receipt: &mut exact_kernel::CommitReceipt,
    ) -> Vec<ViewId> {
        // Rows that showed stop holding their animations, and rows mounted
        // out of their port start to, before a host hears the commit.
        let renewed = std::mem::take(&mut self.renewed);
        for view in shown.revealed {
            // A row bound again where it shows is heard as new (`renewed`),
            // which starts it: only a row that stayed is named revealed.
            if self.kernel.reveal(view) && !renewed.contains(&view) {
                receipt.revealed.extend(self.kernel.arena().key_of(view));
            }
        }
        for view in shown.awaiting {
            self.kernel.await_view(view);
        }
        renewed
    }
}

/// `view`'s `scroll-padding`, top, right, bottom, left, in points, as its
/// committed style resolves it now ([`Update::scroll_padding`]): `env()` and a
/// computed value resolved.
pub(super) fn scroll_padding(kernel: &exact_kernel::Kernel, view: ViewId) -> [f64; 4] {
    let Some(node) = kernel.node(view) else {
        return [0.0; 4];
    };
    let env = &*kernel.arena().env_of(node.key.index);
    let r = &node.style.rare;
    let sides = [
        r.scroll_padding_top.clone(),
        r.scroll_padding_right.clone(),
        r.scroll_padding_bottom.clone(),
        r.scroll_padding_left.clone(),
    ];
    std::array::from_fn(|i| match sides[i].resolve(env) {
        exact_kernel::Dimension::Points(n) => f64::from(on_grid(env, n, CELLS[i])),
        _ => 0.0,
    })
}

/// Each side's cell, top, right, bottom, left.
const CELLS: [f32; 4] = {
    use exact_kernel::style::cells::{COLUMN, ROW};
    [ROW, COLUMN, ROW, COLUMN]
};

/// A scroll length as a terminal lays its spaces out: whole cells under its
/// space rule (LLP 1121 stage 11 (c)), so a keyed jump stays on the rows.
fn on_grid(env: &exact_kernel::Env, px: f32, cell: f32) -> f32 {
    match env.cell_spaces {
        true => exact_kernel::style::cells::space(px, cell),
        false => px,
    }
}

/// A row root's margins as the kernel laid them out (whole cells under a
/// terminal's space rule), for a keyed list jump.
pub(super) fn cell_margins(kernel: &exact_kernel::Kernel, view: ViewId) -> [f64; 4] {
    kernel
        .laid_margins(view)
        .map_or([0.0; 4], |m| m.map(f64::from))
}

/// The expanded target box used by a keyed list jump.
pub(super) fn scroll_margin(kernel: &exact_kernel::Kernel, view: ViewId) -> [f64; 4] {
    let Some(node) = kernel.node(view) else {
        return [0.0; 4];
    };
    let env = kernel.arena().env_of(node.key.index);
    let (env, r) = (&*env, &node.style.rare);
    let sides = [
        r.scroll_margin_top.clone(),
        r.scroll_margin_right.clone(),
        r.scroll_margin_bottom.clone(),
        r.scroll_margin_left.clone(),
    ];
    std::array::from_fn(|i| f64::from(on_grid(env, sides[i].at_basis(env, 0.0), CELLS[i])))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    pub(in crate::runner) fn ordinary_turn_wakes_each_edge_tail_once_per_collection() {
        let plan = contract::compile(
            r#"component App
  state pulse = 0
  action tick
    pulse = pulse + 1
  view
    column
      text `${pulse}`
      list virtualized=true height=64 estimated-item-height=32
        for row in range(1) key=row
          text `${row}`
      list virtualized=true height=64 estimated-item-height=32
        for row in range(8) key=row
          text `${row}`
"#,
        )
        .unwrap();
        for (held, deferred) in [(true, false), (false, true), (true, true)] {
            let mut runner = Runner::boot(
                plan.clone(),
                (),
                Kernel::with_monospace(),
                Default::default(),
                "/",
            )
            .unwrap();
            let before = runner.collections();
            assert_eq!(before.len(), 2);
            for list in &before {
                if held {
                    runner.held_edges.push(list.view);
                }
                if deferred {
                    runner.deferred_edges.push((list.view, Vec::new()));
                }
            }
            let wakes = u64::from(held) + u64::from(deferred);
            runner.act("tick", vec![]).unwrap();
            let after = runner.collections();
            assert_eq!(after.len(), 2);
            runner.act("tick", vec![]).unwrap();
            assert_eq!(runner.collections(), after);
            for (old, rows) in before.iter().zip([1_u64, 8]) {
                assert_eq!(old.rows.len() as u64, rows);
                let within_bound = |snapshot: &CollectionSnapshot| {
                    snapshot.rows.len() as u64 == rows
                        && snapshot.revision - old.revision == wakes
                        && snapshot.rows.iter().zip(&old.rows).all(|(row, previous)| {
                            row.view == previous.view && row.epoch - previous.epoch == wakes * rows
                        })
                };
                let settled = runner.collection(old.view).unwrap();
                assert!(
                    within_bound(&settled),
                    "{rows} rows, held {held}, deferred {deferred}: {settled:?}"
                );
                runner
                    .tree
                    .as_mut()
                    .unwrap()
                    .wake_collection_edge(old.view)
                    .unwrap();
                assert!(!within_bound(&runner.collection(old.view).unwrap()));
            }
        }
    }

    /// A product that selects no lists entry answers a valid report with
    /// nothing, and reads no instance work for it.
    #[test]
    fn a_report_without_the_lists_entry_does_no_work() {
        let plan = contract::compile(
            r#"component App
  view
    scroll height=80 width=180 testId="scroller"
      view height=400
"#,
        )
        .unwrap();
        let mut runner =
            Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/").unwrap();
        runner.links.lists = None;
        assert!(runner.last_instance_work().nodes_visited > 0);
        let handle = runner.kernel().find_first_by_test_id("scroller").unwrap();
        let view = runner.kernel().node_by_key(handle).unwrap().id;
        let report = CollectionFeedback {
            view,
            revision: 0,
            scroll_sequence: 1,
            offset: 0.0,
            port_main: 80.0,
            port_cross: 180.0,
            cross: 180.0,
            padding: [0.0; 2],
            focus_view: None,
            interaction_view: None,
            measurements: Vec::new(),
        };
        let advanced = runner.collection_feedback(report).unwrap();
        assert!(advanced.receipts.is_empty() && advanced.error.is_none());
        assert_eq!(runner.last_instance_work(), Default::default());
    }
}
