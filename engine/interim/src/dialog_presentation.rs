//! Commands follow the scene's acknowledgement and the platform's observed transitions.
use super::*;
use exact_kernel::{NodeKey, PropId};
#[cfg(exact_native)]
use exact_scene::{Dialog, NativeEvent, Table, Target};
use std::{
    cell::Cell,
    rc::{Rc, Weak},
};
type PublishDialogs<S> = fn(&mut Interim<S>) -> Result<Option<Revision>, String>;
type SettleDialogs<S> = fn(&mut Interim<S>, Acknowledgement, DialogReceipt) -> Vec<DialogCommand>;
type Guard = (u32, u32, NodeKey);
type GuardReader<S> = fn(&Runner<S>, u32, u32, &DialogPublication) -> Option<Guard>;
type ImageGuard<S> = fn(&Runner<S>, &DialogPublication, &mut dyn FnMut(&dyn Fn(u32, u32) -> bool));
type GuardedWalk<S> = fn(&Interim<S>, &Runner<S>, &Facts) -> Result<Tables, String>;
pub(super) type GuardedNext<S> = fn(
    &Runner<S>,
    &dyn DialogCarrier<S>,
    &mut host::Host,
    &Facts,
) -> Result<Option<Revision>, String>;

#[cfg(exact_native)]
#[doc(hidden)]
pub struct DialogScene<'a> {
    pub generation_of_dialog: &'a dyn Fn(Node) -> Option<u32>,
    #[cfg(debug_assertions)]
    pub count_rows: &'a dyn Fn() -> usize,
    pub back: Option<(u32, u32)>,
}

#[cfg(exact_native)]
#[doc(hidden)]
pub struct DialogDelta<'a> {
    pub stamp: Acknowledgement,
    pub whole: bool,
    pub effect_only: bool,
    pub removals: &'a mut dyn ExactSizeIterator<Item = (Node, bool, bool)>,
    pub invocations: &'a mut dyn ExactSizeIterator<Item = (Node, Node, u32)>,
}

#[cfg(exact_native)]
#[doc(hidden)]
pub struct DialogBatch {
    commands: Vec<(DialogCommand, NodeKey)>,
    effect: bool,
    visit: ShownVisit,
}

#[cfg(exact_native)]
impl DialogBatch {
    pub fn needs_revision(&self) -> bool {
        self.effect
    }
}

/// Authority shared by the selected engine and its image publisher.
#[doc(hidden)]
#[derive(Clone)]
pub struct CompanionDialogs(Rc<CompanionAuthority>);

struct CompanionAuthority {
    generation: u32,
    receipt: Cell<Option<(Acknowledgement, DialogReceipt)>>,
    retired: Cell<bool>,
}

impl CompanionDialogs {
    pub fn generation(&self) -> u32 {
        self.0.generation
    }

    pub fn retired(&self) -> bool {
        self.0.retired.get()
    }

    pub fn acknowledged(&self, stamp: Acknowledgement) {
        self.0.receipt.set(Some((stamp, DialogReceipt::Silent)));
    }

    #[cfg(exact_native)]
    pub fn applied(&self, stamp: Acknowledgement) {
        self.0.receipt.set(Some((stamp, DialogReceipt::Applied)));
    }

    pub fn refused(&self, stamp: Acknowledgement) {
        self.0.receipt.set(Some((stamp, DialogReceipt::Refused)));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DialogReceipt {
    #[cfg(exact_native)]
    Applied,
    Silent,
    Refused,
}

pub(super) trait DialogCarrier<S: Answering> {
    fn hooks(&self) -> &DialogHooks<S>;
    fn publication(&self) -> &DialogPublication;
    fn publication_mut(&mut self) -> &mut DialogPublication;
}

#[derive(Default)]
struct SelectedDialogs<const BACK: bool>(DialogPublication);

impl<S: Answering, const BACK: bool> DialogCarrier<S> for SelectedDialogs<BACK> {
    fn hooks(&self) -> &DialogHooks<S> {
        const {
            &DialogHooks {
                #[cfg(exact_native)]
                enable: Runner::enable_dialog_commands,
                publish: Interim::publish_dialog_commands::<BACK>,
                walk: if BACK {
                    Some(Interim::walk_with_back_guard)
                } else {
                    None
                },
                back: if BACK {
                    Some(Interim::dispatch_dialog_back)
                } else {
                    None
                },
                guard: if BACK { Some(enabled_back_guard) } else { None },
                image_guard: if BACK {
                    Some(project_image_guard)
                } else {
                    None
                },
                #[cfg(exact_native)]
                prepare: DialogPublication::prepare,
                #[cfg(exact_native)]
                register: Interim::register_dialog_publication,
                reconcile: Interim::reconcile_companion_dialogs,
                #[cfg(exact_native)]
                observe: Interim::observe_dialog_event,
                #[cfg(exact_native)]
                diagnostic: Runner::take_dialog_diagnostic,
                settle: Interim::settle_selected_dialogs,
                discard: Interim::discard_replayed_dialogs,
            }
        }
    }

    fn publication(&self) -> &DialogPublication {
        &self.0
    }

    fn publication_mut(&mut self) -> &mut DialogPublication {
        &mut self.0
    }
}

pub(super) struct DialogHooks<S: Answering> {
    #[cfg(exact_native)]
    pub(super) enable: fn(&mut Runner<S>),
    pub(super) publish: PublishDialogs<S>,
    pub(super) walk: Option<GuardedWalk<S>>,
    back: Option<fn(&mut Interim<S>) -> Option<Verdict>>,
    #[cfg(exact_native)]
    pub(super) diagnostic: fn(&mut Runner<S>) -> Option<String>,
    #[cfg(exact_native)]
    pub(super) observe: fn(&mut Interim<S>, Target, NativeEvent, u64, String) -> Verdict,
    settle: SettleDialogs<S>,
    guard: Option<GuardReader<S>>,
    image_guard: Option<ImageGuard<S>>,
    #[cfg(exact_native)]
    prepare: fn(&mut DialogPublication, &Runner<S>, &DialogScene, ShownVisit) -> DialogBatch,
    #[cfg(exact_native)]
    register: fn(&mut Interim<S>, &DialogScene, Option<DialogDelta>, DialogBatch),
    reconcile: fn(&mut Interim<S>),
    pub(super) discard: fn(&mut Interim<S>),
}

#[derive(Default)]
pub(super) struct DialogPublication {
    flight: Option<DialogFlight>,
    companion: Option<Weak<CompanionAuthority>>,
    #[cfg(exact_native)]
    commands: bool,
    shown: ShownVisit,
    #[cfg(exact_native)]
    expected_open: BTreeMap<Node, u32>,
    #[cfg(exact_native)]
    ordinary_invocations: Invocations,
    #[cfg(exact_native)]
    companion_invocations: Invocations,
    #[cfg(exact_native)]
    shown_companion: bool,
    #[cfg(all(exact_native, exact_canvas_draw))]
    pub(super) canvas_previous: Option<(u64, u64)>,
    #[cfg(debug_assertions)]
    #[cfg(exact_native)]
    work: [usize; 2],
    #[cfg(debug_assertions)]
    delivery_work: std::cell::Cell<[usize; 6]>,
    #[cfg(debug_assertions)]
    seed_walk: bool,
}

#[cfg(exact_native)]
#[derive(Default)]
struct Invocations {
    shown: Option<Acknowledgement>,
    current: BTreeMap<Node, Transition>,
    previous: Option<(u64, InvocationBefore)>,
}

// A delta keeps only the rows it replaced. A whole revision can move the old map.
#[cfg(exact_native)]
enum InvocationBefore {
    Delta(BTreeMap<Node, Option<Transition>>),
    Whole(BTreeMap<Node, Transition>),
}

#[cfg(exact_native)]
impl Invocations {
    fn acknowledge(
        &mut self,
        stamp: Acknowledgement,
        whole: bool,
        mut changes: BTreeMap<Node, Option<Transition>>,
    ) {
        let before = if whole {
            let before = std::mem::take(&mut self.current);
            self.current.extend(
                changes
                    .into_iter()
                    .filter_map(|(node, value)| value.map(|value| (node, value))),
            );
            InvocationBefore::Whole(before)
        } else {
            for (&node, value) in &mut changes {
                *value = match value.take() {
                    Some(value) => self.current.insert(node, value),
                    None => self.current.remove(&node),
                };
            }
            InvocationBefore::Delta(changes)
        };
        self.previous = self
            .shown
            .replace(stamp)
            .filter(|shown| shown.generation == stamp.generation)
            .map(|shown| (shown.revision, before));
    }

    fn holds(&self, revision: u64) -> bool {
        self.shown.is_some_and(|stamp| stamp.revision == revision)
            || self
                .previous
                .as_ref()
                .is_some_and(|(shown, _)| *shown == revision)
    }

    fn at(
        &self,
        revision: u64,
        node: Node,
        #[cfg(debug_assertions)] reads: &mut usize,
    ) -> Option<Transition> {
        #[cfg(debug_assertions)]
        {
            *reads += 1;
        }
        match &self.previous {
            Some((shown, before)) if *shown == revision => match before {
                InvocationBefore::Delta(undo) => undo.get(&node).copied().unwrap_or_else(|| {
                    #[cfg(debug_assertions)]
                    {
                        *reads += 1;
                    }
                    self.current.get(&node).copied()
                }),
                InvocationBefore::Whole(whole) => whole.get(&node).copied(),
            },
            _ => self.current.get(&node).copied(),
        }
    }
}

struct DialogFlight {
    stamp: Acknowledgement,
    companion: bool,
    #[cfg(debug_assertions)]
    #[cfg(exact_native)]
    excess_work: usize,
    visit: ShownVisit,
    #[cfg(exact_native)]
    retired: Vec<Node>,
    #[cfg(exact_native)]
    commands: Vec<(DialogCommand, NodeKey)>,
    #[cfg(exact_native)]
    invocations: BTreeMap<Node, Option<Transition>>,
    #[cfg(exact_native)]
    whole: bool,
}

#[cfg(exact_native)]
#[derive(Clone, Copy)]
struct Transition {
    node: Node,
    generation: u32,
    open: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct ShownVisit {
    id: u64,
    guard: Option<Guard>,
}

impl ShownVisit {
    fn conflicts_with(self, live: Self) -> bool {
        self != live && (self.guard.is_some() || live.guard.is_some())
    }
}

impl<S: Answering> Interim<S> {
    /// Select authored Back before opening the first URL. Returns whether the plan uses it.
    pub fn select_back_guards(&mut self) -> Result<bool, String> {
        if self.runner.is_some() {
            return Err("select Back guards before opening the first URL".into());
        }
        if !back_guards_required(&self.plan) {
            return Ok(false);
        }
        if !self.scene.has_live_input_bindings() {
            return Err("missing links: live input bindings; supply the checked router input bindings for Back guards".into());
        }
        if self
            .dialogs
            .as_ref()
            .is_none_or(|carrier| carrier.hooks().guard.is_none())
        {
            let publication = self
                .dialogs
                .take()
                .map_or_else(DialogPublication::default, |mut carrier| {
                    std::mem::take(carrier.publication_mut())
                });
            self.dialogs = Some(Box::new(SelectedDialogs::<true>(publication)));
        }
        Ok(true)
    }

    /// Select dialog actions and the plan's authored Back guards before opening.
    #[cfg(exact_native)]
    pub fn select_dialog_commands(&mut self) -> Result<bool, String> {
        let selected = self.select_dialog_actions()?;
        self.select_back_guards()?;
        Ok(selected)
    }

    /// Select only dialog actions for a registry that selects authored Back independently.
    #[cfg(exact_native)]
    pub fn select_dialog_actions(&mut self) -> Result<bool, String> {
        if self.runner.is_some() {
            return Err("select dialog commands before opening the first URL".into());
        }
        let selected = dialog_commands_required(&self.plan);
        if selected && !self.dialog_commands_selected() {
            let generation = dialog_generation(self.scene.session())?;
            self.scene.select_generation(generation)?;
            self.scene.enable_dialog_popovers();
            self.dialogs
                .get_or_insert_with(|| Box::<SelectedDialogs<false>>::default())
                .publication_mut()
                .commands = true;
        }
        Ok(selected)
    }

    #[doc(hidden)]
    #[cfg(exact_native)]
    pub fn dialog_commands_selected(&self) -> bool {
        self.dialogs
            .as_ref()
            .is_some_and(|carrier| carrier.publication().commands)
    }

    /// Give the selected image publisher an acknowledgement scope in this engine.
    #[doc(hidden)]
    pub fn open_companion_dialogs(
        &mut self,
        session: u64,
    ) -> Result<Option<CompanionDialogs>, String> {
        let Some(carrier) = self.dialogs.as_mut() else {
            return Ok(None);
        };
        if self.scene.session() != session {
            return Err("use the image publisher for this engine's session".into());
        }
        let publication = carrier.publication_mut();
        if publication
            .companion
            .as_ref()
            .and_then(Weak::upgrade)
            .is_some()
        {
            return Err("reuse this engine's selected image publisher".into());
        }
        #[cfg(exact_native)]
        let generation = dialog_generation(session)?;
        #[cfg(not(exact_native))]
        let generation = 1;
        if publication
            .flight
            .as_ref()
            .is_some_and(|flight| flight.companion)
        {
            publication.flight = None;
        }
        let companion = Rc::new(CompanionAuthority {
            generation,
            receipt: Cell::new(None),
            retired: Cell::new(false),
        });
        #[cfg(exact_native)]
        {
            publication.companion_invocations = Invocations::default();
        }
        publication.companion = Some(Rc::downgrade(&companion));
        Ok(Some(CompanionDialogs(companion)))
    }

    #[doc(hidden)]
    pub fn owns_companion_dialogs(&self, companion: &CompanionDialogs) -> bool {
        self.dialogs
            .as_ref()
            .and_then(|carrier| carrier.publication().companion.as_ref())
            .is_some_and(|active| active.as_ptr() == Rc::as_ptr(&companion.0))
    }

    #[doc(hidden)]
    pub fn with_image_guard<R>(
        &self,
        publish: impl FnOnce(Option<&dyn Fn(u32, u32) -> bool>) -> R,
    ) -> R {
        let Some((runner, carrier)) = self.runner.as_ref().zip(self.dialogs.as_deref()) else {
            return publish(None);
        };
        let Some(project) = carrier.hooks().image_guard else {
            return publish(None);
        };
        let mut publish = Some(publish);
        let mut result = None;
        project(runner, carrier.publication(), &mut |guard| {
            result = Some(publish.take().unwrap()(Some(guard)));
        });
        result.unwrap()
    }

    /// Publish the base companion's visit with the revision that carries it.
    #[doc(hidden)]
    #[cfg(not(exact_native))]
    pub fn publish_companion_back<R>(
        &mut self,
        back: Option<(u32, u32)>,
        publish: impl FnOnce(bool) -> Result<(R, Option<Acknowledgement>), String>,
    ) -> Result<R, String> {
        self.reconcile_companion_dialogs();
        let carrier = self.dialogs.as_mut().unwrap();
        let read = carrier.hooks().guard;
        let publication = carrier.publication_mut();
        let visit = publication.read_visit(self.runner.as_ref().unwrap(), self.at.top, back, read);
        let free = publication.flight.is_none();
        let (revision, stamp) = publish(free && publication.shown.conflicts_with(visit))?;
        if let Some(stamp) = stamp.filter(|_| free) {
            publication.flight = Some(DialogFlight {
                stamp,
                visit,
                companion: true,
            });
        }
        Ok(revision)
    }

    #[doc(hidden)]
    #[cfg(exact_native)]
    pub fn prepare_companion_dialogs(&mut self, scene: &DialogScene<'_>) -> Option<DialogBatch> {
        let hooks = self.dialogs.as_ref()?.hooks();
        let (reconcile, prepare, read) = (hooks.reconcile, hooks.prepare, hooks.guard);
        reconcile(self);
        let publication = self.dialogs.as_mut()?.publication_mut();
        let runner = self.runner.as_ref()?;
        publication.flight.is_none().then(|| {
            let visit = publication.read_visit(runner, self.at.top, scene.back, read);
            prepare(publication, runner, scene, visit)
        })
    }

    #[doc(hidden)]
    #[cfg(exact_native)]
    pub fn publish_companion_dialogs(
        &mut self,
        scene: &DialogScene<'_>,
        delta: Option<DialogDelta<'_>>,
        batch: DialogBatch,
    ) {
        if let Some(carrier) = &self.dialogs {
            (carrier.hooks().register)(self, scene, delta, batch);
        }
    }

    #[doc(hidden)]
    #[cfg(exact_native)]
    pub fn release_companion_dialogs(&mut self, shown: Acknowledgement) -> Vec<DialogCommand> {
        let Some(scope) = self
            .dialogs
            .as_ref()
            .and_then(|carrier| carrier.publication().companion.as_ref())
            .and_then(Weak::upgrade)
        else {
            return Vec::new();
        };
        if scope.receipt.get() != Some((shown, DialogReceipt::Applied)) {
            return Vec::new();
        }
        scope.receipt.set(None);
        self.settle_dialog_publication(shown, DialogReceipt::Applied)
    }

    #[cfg(exact_native)]
    pub(super) fn acknowledge_dialog_scene(
        &mut self,
        shown: Acknowledgement,
        receipt: DialogReceipt,
    ) -> Result<Vec<DialogCommand>, Verdict> {
        match self.scene.acknowledge(shown) {
            Verdict::Accepted => Ok(self.settle_dialog_publication(shown, receipt)),
            verdict => Err(verdict),
        }
    }

    #[cfg(all(exact_native, exact_canvas_draw))]
    pub(super) fn canvas_owns_dialog_publication(&self) -> bool {
        self.draw_surfaces.is_some() && self.dialogs.is_some()
    }

    #[cfg(all(exact_native, exact_canvas_draw))]
    pub(super) fn has_dialog_commands_pending(&self) -> bool {
        self.dialog_commands_selected()
            && self
                .runner
                .as_ref()
                .is_some_and(|runner| !runner.dialog_commands().is_empty())
    }

    #[doc(hidden)]
    #[cfg(exact_native)]
    pub fn update_presented_dialogs(&mut self, open: &[Node]) {
        if let Some(runner) = &mut self.runner {
            runner.top_layer(open);
        }
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn seed_dialog_walk(&mut self, seed: bool) {
        #[cfg(exact_native)]
        if self.dialog_commands_selected() {
            self.runner.as_mut().unwrap().seed_dialog_walk(seed);
        }
        self.dialogs.as_mut().unwrap().publication_mut().seed_walk = seed;
    }

    /// Counts command checks, expectation updates, removals, invocation row operations,
    /// guard candidates and their ancestor visits, including failed attempts.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn take_dialog_delivery_work(&mut self) -> [usize; 6] {
        self.dialogs
            .as_ref()
            .map_or([0; 6], |carrier| carrier.publication().delivery_work.take())
    }

    /// Development counts for projected operations, id candidates, ancestors, effects read
    /// and revisions made to carry an effect alone.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    #[cfg(exact_native)]
    pub fn take_dialog_work(&mut self) -> [usize; 5] {
        let [ops, ids, ancestors] = self.runner.as_mut().unwrap().take_dialog_work();
        let [effects, revisions] = self.dialogs.as_mut().map_or([0; 2], |carrier| {
            std::mem::take(&mut carrier.publication_mut().work)
        });
        [ops, ids, ancestors, effects, revisions]
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    #[cfg(exact_native)]
    pub fn take_dialog_calls(&mut self) -> [usize; 3] {
        self.runner.as_mut().unwrap().take_dialog_calls()
    }

    fn walk_with_back_guard(&self, runner: &Runner<S>, facts: &Facts) -> Result<Tables, String> {
        let guard = guard_reader(Some(runner), self.dialogs.as_deref());
        self.scene.walk(
            runner.kernel(),
            &Facts {
                back_guard: guard.as_ref().map(|read| read as &dyn Fn(u32, u32) -> bool),
                ..*facts
            },
        )
    }

    fn next_with_back_guard(
        runner: &Runner<S>,
        carrier: &dyn DialogCarrier<S>,
        host: &mut host::Host,
        facts: &Facts,
    ) -> Result<Option<Revision>, String> {
        let guard = guard_reader(Some(runner), Some(carrier));
        host.next(
            runner.kernel(),
            &Facts {
                back_guard: guard.as_ref().map(|read| read as &dyn Fn(u32, u32) -> bool),
                ..*facts
            },
        )
    }

    fn publish_dialog_commands<const BACK: bool>(&mut self) -> Result<Option<Revision>, String> {
        let next: Option<GuardedNext<S>> = if BACK {
            Some(Self::next_with_back_guard)
        } else {
            None
        };
        let revision = self.next_scene_revision(next)?;
        self.reconcile_companion_dialogs();
        let Some(runner) = &self.runner else {
            return Ok(revision);
        };
        let carrier = self.dialogs.as_mut().unwrap();
        let read = carrier.hooks().guard;
        let publication = carrier.publication_mut();
        if publication.flight.is_some() {
            return Ok(revision);
        }
        let snapshot = self.scene.snapshot();
        let back = read.and_then(|_| {
            snapshot
                .entry(self.at.top)
                .filter(|entry| entry.back_guarded() && !snapshot.inert(entry.node))
                .map(|entry| (entry.node, entry.outlet))
        });
        let visit = publication.read_visit(runner, self.at.top, back, read);
        #[cfg(exact_native)]
        let facts = DialogScene {
            generation_of_dialog: &|node| dialog_node(snapshot, node),
            #[cfg(debug_assertions)]
            count_rows: &|| snapshot.tables().items.len(),
            back,
        };
        #[cfg(exact_native)]
        let batch = publication.prepare(runner, &facts, visit);
        #[cfg(exact_native)]
        let effect = batch.needs_revision();
        #[cfg(not(exact_native))]
        let effect = publication.shown.conflicts_with(visit);
        let effect_only = revision.is_none() && effect;
        let revision = match revision {
            None if effect_only => Some(self.scene.effect_revision()?),
            revision => revision,
        };
        #[cfg(not(exact_native))]
        if let Some(revision) = &revision {
            let h = revision.header;
            let stamp = Acknowledgement::new(h.session, h.revision, h.generation);
            publication.flight = Some(DialogFlight {
                stamp,
                visit,
                companion: false,
            });
        }
        #[cfg(exact_native)]
        if let Some(revision) = &revision {
            let h = revision.header;
            let stamp = Acknowledgement::new(h.session, h.revision, h.generation);
            let snapshot = self.scene.snapshot();
            let facts = DialogScene {
                generation_of_dialog: &|node| dialog_node(snapshot, node),
                #[cfg(debug_assertions)]
                count_rows: &|| snapshot.tables().items.len(),
                back,
            };
            let delta = DialogDelta {
                stamp,
                whole: h.whole != 0,
                effect_only,
                removals: &mut revision.removals.iter().map(|r| {
                    (
                        r.key as Node,
                        r.table == Table::Node as u32 || r.table == Table::Dialog as u32,
                        r.table == Table::Node as u32 || r.table == Table::Invocation as u32,
                    )
                }),
                invocations: &mut revision
                    .invocations
                    .iter()
                    .map(|r| (r.node, r.target, r.command)),
            };
            publication.register(&facts, delta, batch, false);
        }
        #[cfg(exact_native)]
        if publication.commands {
            self.runner.as_mut().unwrap().release_dialog_commands();
        }
        Ok(revision)
    }

    #[cfg(exact_native)]
    fn register_dialog_publication(
        &mut self,
        scene: &DialogScene<'_>,
        delta: Option<DialogDelta<'_>>,
        batch: DialogBatch,
    ) {
        let publication = self.dialogs.as_mut().unwrap().publication_mut();
        let runner = self.runner.as_mut().unwrap();
        if let Some(delta) = delta {
            publication.register(scene, delta, batch, true);
        }
        if publication.commands {
            runner.release_dialog_commands();
        }
    }

    #[doc(hidden)]
    pub fn presented_visit(&self) -> u64 {
        self.at.top
    }

    fn reconcile_companion_dialogs(&mut self) {
        let publication = self.dialogs.as_ref().unwrap().publication();
        let pending = publication
            .flight
            .as_ref()
            .filter(|flight| flight.companion)
            .and_then(
                |flight| match publication.companion.as_ref().and_then(Weak::upgrade) {
                    Some(companion) => companion.receipt.take(),
                    None => Some((flight.stamp, DialogReceipt::Refused)),
                },
            );
        if let Some((stamp, receipt)) = pending {
            self.settle_selected_dialogs(stamp, receipt);
        }
    }

    pub(super) fn follow_back(&mut self) -> Option<Verdict> {
        let hooks = self.dialogs.as_ref()?.hooks();
        let dispatch = hooks.back;
        (hooks.reconcile)(self);
        dispatch?(self)
    }

    fn dispatch_dialog_back(&mut self) -> Option<Verdict> {
        let carrier = self.dialogs.as_ref()?;
        let reader = carrier.hooks().guard?;
        let publication = carrier.publication();
        let shown = publication.shown;
        let runner = self.runner.as_ref()?;
        let facts = self.at.scene_facts();
        #[cfg(exact_native)]
        let pressed = |id| {
            runner
                .handlers_of(id)
                .contains(&exact_plan::EventKind::Press)
        };
        #[cfg(exact_native)]
        let facts = Facts {
            pressed: Some(&pressed),
            ..facts
        };
        let live = self
            .scene
            .live_navigation_binding(self.at.top, runner.kernel(), &facts)
            .and_then(|(entry, outlet)| reader(runner, entry, outlet, publication));
        if shown.conflicts_with(ShownVisit {
            id: self.at.top,
            guard: live,
        }) {
            return Some(Verdict::Dropped);
        }
        let (_, id, _) = live?;
        let runner = self.runner.as_mut()?;
        Some(committed(
            &mut self.at.refusal,
            runner.dispatch(id, Raw::Press),
        ))
    }

    fn discard_replayed_dialogs(&mut self) {
        let dialogs = self.dialogs.as_mut().unwrap().publication_mut();
        dialogs.flight = None;
        if let Some(companion) = dialogs.companion.take().and_then(|scope| scope.upgrade()) {
            companion.retired.set(true);
        }
        #[cfg(exact_native)]
        {
            if let Some(runner) = &mut self.runner {
                runner.release_dialog_commands();
                runner.top_layer(&[]);
            }
            dialogs.expected_open.clear();
            dialogs.ordinary_invocations = Invocations::default();
            dialogs.companion_invocations = Invocations::default();
            dialogs.shown_companion = false;
            #[cfg(exact_canvas_draw)]
            {
                dialogs.canvas_previous = None;
            }
        }
        dialogs.shown = ShownVisit::default();
        self.scene.republish_after_replay();
    }

    pub(super) fn settle_dialog_publication(
        &mut self,
        shown: Acknowledgement,
        receipt: DialogReceipt,
    ) -> Vec<DialogCommand> {
        let Some(carrier) = &self.dialogs else {
            return Vec::new();
        };
        (carrier.hooks().settle)(self, shown, receipt)
    }

    fn settle_selected_dialogs(
        &mut self,
        shown: Acknowledgement,
        receipt: DialogReceipt,
    ) -> Vec<DialogCommand> {
        let dialogs = self.dialogs.as_mut().unwrap().publication_mut();
        let Some(flight) = dialogs.flight.take_if(|flight| flight.stamp == shown) else {
            return Vec::new();
        };
        if matches!(receipt, DialogReceipt::Refused) {
            return Vec::new();
        }
        dialogs.shown = flight.visit;
        #[cfg(not(exact_native))]
        return Vec::new();
        #[cfg(exact_native)]
        {
            dialogs.shown_companion = flight.companion;
            for node in flight.retired {
                dialogs.expected_open.remove(&node);
            }
            if dialogs.commands {
                let invocations = if flight.companion {
                    &mut dialogs.companion_invocations
                } else {
                    &mut dialogs.ordinary_invocations
                };
                #[cfg(debug_assertions)]
                dialogs.delivery_work.update(|mut work| {
                    work[3] += flight.invocations.len()
                        + invocations
                            .previous
                            .as_ref()
                            .map_or(0, |(_, before)| match before {
                                InvocationBefore::Delta(undo) => undo.len(),
                                InvocationBefore::Whole(whole) => whole.len(),
                            });
                    work
                });
                invocations.acknowledge(shown, flight.whole, flight.invocations);
            }
            if matches!(receipt, DialogReceipt::Silent) {
                return Vec::new();
            }
            #[cfg(debug_assertions)]
            dialogs.delivery_work.update(|mut work| {
                work[0] += flight.commands.len() + flight.excess_work;
                work
            });
            flight
                .commands
                .into_iter()
                .filter_map(|(command, key)| {
                    let open = command.action == DialogAction::ShowModal;
                    if (dialogs.expected_open.get(&command.target) == Some(&key.generation)) == open
                    {
                        return None;
                    }
                    dialogs.advance(Transition {
                        node: command.target,
                        generation: key.generation,
                        open,
                    });
                    Some(command)
                })
                .collect()
        }
    }

    #[cfg(exact_native)]
    fn observe_dialog_event(
        &mut self,
        target: Target,
        kind: NativeEvent,
        request: u64,
        value: String,
    ) -> Verdict {
        if !matches!(kind, NativeEvent::Activate | NativeEvent::Close)
            || !self.dialogs.as_ref().unwrap().publication().commands
        {
            return self.dispatch_native(target, kind, request, value);
        }
        self.reconcile_companion_dialogs();
        let dialogs = self.dialogs.as_ref().unwrap().publication();
        let displayed = dialogs.invocation_base(dialogs.shown_companion);
        let flight = dialogs.flight.as_ref().filter(|flight| {
            flight.stamp.revision == target.revision
                && (flight.companion == dialogs.shown_companion
                    || !displayed.holds(target.revision))
        });
        let invocations = flight.map_or(displayed, |flight| {
            dialogs.invocation_base(flight.companion)
        });
        if kind == NativeEvent::Activate && flight.is_none() && !invocations.holds(target.revision)
        {
            self.at.refusal = Some(format!(
                "native Activate revision {} is retired or was never published. Post a target from a held revision.",
                target.revision,
            ));
            return Verdict::Dropped;
        }
        #[cfg(debug_assertions)]
        let mut reads = 0;
        let transition = match kind {
            NativeEvent::Activate => {
                let overlay = flight.and_then(|flight| {
                    #[cfg(debug_assertions)]
                    {
                        reads += 1;
                    }
                    flight
                        .invocations
                        .get(&target.node)
                        .copied()
                        .or_else(|| flight.whole.then_some(None))
                });
                overlay.unwrap_or_else(|| {
                    invocations.at(
                        target.revision,
                        target.node,
                        #[cfg(debug_assertions)]
                        &mut reads,
                    )
                })
            }
            NativeEvent::Close
                if dialogs.expected_open.get(&target.node) == Some(&target.generation) =>
            {
                Some(Transition {
                    node: target.node,
                    generation: target.generation,
                    open: false,
                })
            }
            _ => None,
        };
        #[cfg(debug_assertions)]
        {
            if dialogs.seed_walk && kind == NativeEvent::Activate {
                std::hint::black_box(invocations.at(target.revision, target.node, &mut reads));
            }
            dialogs.delivery_work.update(|mut work| {
                work[3] += reads;
                work
            });
        }
        let verdict = self.dispatch_native(target, kind, request, value);
        if let Some(transition) = transition {
            // Dismissal happened on the platform before this turn, even if its handler refuses.
            let dismissal = kind == NativeEvent::Close;
            let accepted_activation = verdict == Verdict::Accepted
                && self
                    .runner
                    .as_ref()
                    .and_then(|runner| runner.kernel().node(transition.node))
                    .is_some_and(|node| node.key.generation == transition.generation);
            if dismissal || accepted_activation {
                self.dialogs
                    .as_mut()
                    .unwrap()
                    .publication_mut()
                    .advance(transition);
            }
        }
        verdict
    }
}

#[cfg(exact_native)]
fn dialog_generation(session: u64) -> Result<u32, String> {
    exact_engine_api::reply_authority::ReplyEpoch::default()
        .construction(session)
        .stamp
        .scene_generation()
}

#[cfg(exact_native)]
fn dialog_node(snapshot: &exact_scene::Snapshot, node: Node) -> Option<u32> {
    snapshot.row::<Dialog>(node)?;
    Some(snapshot.item(node)?.node.generation)
}

#[inline(always)]
fn guard_reader<'a, S: Answering>(
    runner: Option<&'a Runner<S>>,
    carrier: Option<&'a dyn DialogCarrier<S>>,
) -> Option<impl Fn(u32, u32) -> bool + 'a> {
    let runner = runner?;
    let carrier = carrier?;
    let publication = carrier.publication();
    let reader = carrier.hooks().guard?;
    Some(move |node, outlet| reader(runner, node, outlet, publication).is_some())
}

fn project_image_guard<S: Answering>(
    runner: &Runner<S>,
    publication: &DialogPublication,
    publish: &mut dyn FnMut(&dyn Fn(u32, u32) -> bool),
) {
    publish(&|node, outlet| enabled_back_guard(runner, node, outlet, publication).is_some());
}

fn enabled_back_guard<S: Answering>(
    runner: &Runner<S>,
    entry: u32,
    outlet: u32,
    _publication: &DialogPublication,
) -> Option<Guard> {
    let kernel = runner.kernel();
    let outlet = kernel.node(outlet)?;
    let name = outlet
        .props
        .str(PropId::NavigationBack)
        .filter(|name| !name.is_empty())?;
    let candidates = kernel.find_by_id(name);
    #[cfg(debug_assertions)]
    let work = &_publication.delivery_work;
    #[cfg(debug_assertions)]
    work.update(|mut counts| {
        counts[4] += candidates.len();
        if _publication.seed_walk {
            counts[4] += kernel.arena().iter_live().count();
        }
        counts
    });
    // A visit mounted inside another entry of its outlet is covered with that entry.
    let mut parent = kernel.node(entry)?.parent;
    while let Some(id) = parent.filter(|&id| id != outlet.id) {
        #[cfg(debug_assertions)]
        work.update(|mut counts| {
            counts[5] += 1;
            counts
        });
        let ancestor = kernel.node(id)?;
        if ancestor
            .props
            .str(PropId::NavigationKey)
            .is_some_and(|key| key.parse::<u64>().is_ok())
        {
            return None;
        }
        parent = ancestor.parent;
    }
    candidates
        .into_iter()
        .filter_map(|key| kernel.node_by_key(key))
        .filter(|node| {
            node.props.bool(PropId::Disabled) != Some(true)
                && runner
                    .handlers_of(node.id)
                    .contains(&exact_plan::EventKind::Press)
        })
        .filter_map(|node| {
            let scope =
                std::iter::successors(Some(node.id), |&id| kernel.node(id)?.parent).find(|&id| {
                    #[cfg(debug_assertions)]
                    work.update(|mut counts| {
                        counts[5] += 1;
                        counts
                    });
                    id == entry
                        || id == outlet.id
                        || kernel
                            .node(id)
                            .is_some_and(|node| node.props.contains(PropId::NavigationKey))
                });
            match scope {
                Some(id) if id == entry => Some((false, node)),
                Some(id) if id == outlet.id => Some((true, node)),
                None => Some((true, node)),
                _ => None,
            }
        })
        .min_by_key(|(shared, node)| (*shared, node.id))
        .map(|(_, node)| (entry, node.id, node.key))
}

impl DialogPublication {
    fn read_visit<S: Answering>(
        &self,
        runner: &Runner<S>,
        id: u64,
        binding: Option<(u32, u32)>,
        read: Option<GuardReader<S>>,
    ) -> ShownVisit {
        let guard = binding
            .zip(read)
            .and_then(|((node, outlet), read)| read(runner, node, outlet, self));
        ShownVisit { id, guard }
    }

    #[cfg(exact_native)]
    fn invocation_base(&self, companion: bool) -> &Invocations {
        if companion {
            &self.companion_invocations
        } else {
            &self.ordinary_invocations
        }
    }

    #[cfg(exact_native)]
    pub(super) fn commands_selected(&self) -> bool {
        self.commands
    }

    #[cfg(exact_native)]
    fn prepare<S: Answering>(
        &mut self,
        runner: &Runner<S>,
        scene: &DialogScene<'_>,
        visit: ShownVisit,
    ) -> DialogBatch {
        let rows = if self.commands {
            runner.dialog_commands()
        } else {
            &[]
        };
        #[cfg(debug_assertions)]
        {
            self.work[0] += rows.len();
        }
        let commands: Vec<_> = rows
            .iter()
            .filter_map(|&(target, key, action)| {
                ((scene.generation_of_dialog)(target) == Some(key.generation))
                    .then_some((DialogCommand { target, action }, key))
            })
            .collect();
        let effect = commands.iter().any(|(command, key)| {
            (self.expected_open.get(&command.target) == Some(&key.generation))
                != (command.action == DialogAction::ShowModal)
        });
        DialogBatch {
            commands,
            effect: effect || self.shown.conflicts_with(visit),
            visit,
        }
    }

    #[cfg(exact_native)]
    fn register(
        &mut self,
        scene: &DialogScene<'_>,
        delta: DialogDelta<'_>,
        batch: DialogBatch,
        companion: bool,
    ) {
        let DialogDelta {
            stamp,
            whole,
            effect_only: _effect_only,
            removals,
            invocations,
        } = delta;
        #[cfg(debug_assertions)]
        {
            self.work[1] += usize::from(_effect_only);
            self.delivery_work.update(|mut work| {
                work[2] += removals.len()
                    + if whole {
                        self.expected_open.len()
                    } else {
                        removals.len()
                    };
                work[3] += invocations.len();
                work
            });
        }
        let mut retired = Vec::new();
        let mut transitions = BTreeMap::new();
        if whole {
            retired.extend(
                self.expected_open
                    .iter()
                    .filter_map(|(&node, &generation)| {
                        ((scene.generation_of_dialog)(node) != Some(generation)).then_some(node)
                    }),
            );
        }
        for (node, dialog, invocation) in removals {
            if !whole && dialog {
                retired.push(node);
            }
            if invocation {
                transitions.insert(node, None);
            }
        }
        transitions.extend(
            invocations.map(|(node, target, command)| {
                (node, Transition::invocation(scene, target, command))
            }),
        );
        self.flight = Some(DialogFlight {
            stamp,
            visit: batch.visit,
            retired,
            commands: batch.commands,
            invocations: transitions,
            whole,
            companion,
            #[cfg(debug_assertions)]
            excess_work: if self.seed_walk {
                (scene.count_rows)()
            } else {
                0
            },
        });
    }

    #[cfg(exact_native)]
    fn advance(
        &mut self,
        Transition {
            node,
            generation,
            open,
        }: Transition,
    ) {
        #[cfg(debug_assertions)]
        self.delivery_work.update(|mut work| {
            work[1] += 1;
            work
        });
        if open {
            self.expected_open.insert(node, generation);
        } else if self.expected_open.get(&node) == Some(&generation) {
            self.expected_open.remove(&node);
        }
    }
}

#[cfg(exact_native)]
impl Transition {
    fn invocation(scene: &DialogScene<'_>, node: Node, command: u32) -> Option<Self> {
        let command = Some(command);
        let open = if command == exact_scene::native_command("show-modal").ok() {
            true
        } else if command == exact_scene::native_command("close").ok() {
            false
        } else {
            return None;
        };
        Some(Self {
            node,
            generation: (scene.generation_of_dialog)(node)?,
            open,
        })
    }
}

#[cfg(exact_native)]
macro_rules! dialog_commands {
    ($($head:tt)*) => { $($head)* {
        fn acknowledge_dialogs(
            &mut self,
            shown: Acknowledgement,
        ) -> Result<Vec<DialogCommand>, Verdict> {
            let engine = self.interim();
            #[cfg(exact_canvas_draw)]
            if engine.canvas_owns_dialog_publication() {
                return Err(Verdict::OutOfOrder);
            }
            engine.acknowledge_dialog_scene(shown, DialogReceipt::Applied)
        }

        fn set_presented_dialogs(&mut self, open: &[Node]) {
            self.interim().update_presented_dialogs(open);
        }
    } };
}

#[cfg(exact_native)]
dialog_commands!(impl<S: Answering> DialogCommands for Interim<S> where Interim<S>: Engine);
#[cfg(exact_native)]
dialog_commands!(impl<S: Answering> DialogCommands for Calling<S>);
#[cfg(exact_native)]
dialog_commands!(impl<const INPUTS: bool> DialogCommands for Selected<INPUTS>);

#[cfg(exact_native)]
impl<S: Answering> Interim<S> {
    /// Consume a navigation observation against the image publisher's own scene.
    #[doc(hidden)]
    pub fn run_image_navigation(
        &mut self,
        admit: impl FnOnce(&Self, &Observation, &[u8]) -> Verdict,
    ) -> Option<Verdict> {
        use exact_scene::{Observed, Phase};

        if !matches!(
            self.at.queue.front(),
            Some(Event::Observed { record, .. }) if record.kind == Observed::Navigation as u32
        ) {
            return None;
        }
        let (event, arrival) = match self.pop_posted::<false>(&mut false)? {
            Ok(posted) => posted,
            Err(verdict) => return Some(verdict),
        };
        let Event::Observed { record, value } = &event else {
            unreachable!()
        };
        let checked = admit(self, record, value);
        let completed = record.phase == Phase::Completed as u32;
        Some(self.with_posted_arrival(arrival, |engine| {
            engine.turn(Cause::Event(event), |engine| {
                if checked != Verdict::Accepted || !completed {
                    return checked;
                }
                if let Some(verdict) = engine.follow_back() {
                    return verdict;
                }
                let Some(runner) = &mut engine.runner else {
                    return Verdict::Ended;
                };
                committed(&mut engine.at.refusal, runner.host_back(engine.at.top))
            })
        }))
    }
}
