//! The host seam over the kernel (LLP 1172.023.000 R13, R14).
#![forbid(unsafe_code)]
mod web_entry;
use exact_engine_api::*;
use exact_kernel::{AxisOffer, Kernel, TextMeasureRequest, TextMeasurer, TextMetrics};
#[cfg(all(exact_native, debug_assertions))]
use exact_scene::Snapshot;
use exact_scene::{
    live_target, AdmissionCheck, Facts, InputBindings, LiveCoverage, LiveInput, Observed, Phase,
    Producer, Revision, Tables, Target,
};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, sync::Arc};

pub fn valid(v: Viewport) -> bool {
    [v.width, v.height, v.font]
        .into_iter()
        .all(|n| n.is_finite() && n > 0.)
}
pub struct Measure(pub Rc<dyn Platform>);
impl TextMeasurer for Measure {
    fn measure(&mut self, r: &TextMeasureRequest<'_>) -> TextMetrics {
        let text: String = r.runs.iter().map(|r| r.text.as_ref()).collect();
        let width = match r.width {
            AxisOffer::Definite(w) => w,
            AxisOffer::MinContent => 0.,
            AxisOffer::MaxContent => f32::INFINITY,
        };
        let m = self.0.measure(&text, r.runs[0].style.font_size, width);
        TextMetrics {
            width: m.width,
            height: m.height,
            first_baseline: Some(m.baseline),
            pending: false,
        }
    }
}
/// How a host makes its next revision. Each is linked only where it is named, so an app pays
/// for the one its registry selects (LLP 1172.023.000 R11).
pub type Publish = fn(&mut Host, &Kernel, &Facts) -> Result<Option<Revision>, String>;
/// From the kernel's change receipts, at a cost that follows the change (R7).
pub const RECEIPTS: Publish = |h, k, f| h.scene.publish_keeping(k, f, &h.composing);
/// The settled kernel's walk, compared with what the consumer acknowledged (R6): the same
/// revisions, at a cost that follows the screen.
pub const WALK: Publish = |h, k, f| h.walk(k, f).and_then(|t| h.scene.walked(t));
#[derive(Debug)]
pub struct Host {
    session: u64,
    scene: Producer,
    publish: Publish,
    flight: bool,
    composing: BTreeMap<Node, (u32, u32, String)>,
    input: RefCell<Admission>,
    walk_coverage: bool,
    #[cfg(exact_native)]
    dialog_popovers: bool,
    #[cfg(debug_assertions)]
    stamp_checks: std::cell::Cell<usize>,
    #[cfg(all(exact_native, debug_assertions))]
    input_work: std::cell::Cell<[usize; 2]>,
}
#[derive(Debug, Default)]
struct Admission {
    stamp: Option<(Arc<()>, u64, u64)>,
    publishable: bool,
    bindings: Option<Box<dyn LiveCoverage>>,
}

impl Admission {
    fn since(&self, kernel: &Kernel) -> Option<u64> {
        let (domain, incarnation, epoch) = self.stamp.as_ref()?;
        (*incarnation == kernel.incarnation()
            && Arc::ptr_eq(domain, kernel.arena().allocation_stamp().0))
        .then_some(*epoch)
    }

    #[inline]
    fn retain(&mut self, kernel: &Kernel, facts: &Facts, check: AdmissionCheck) {
        let since = self.since(kernel);
        let epoch = kernel.epoch();
        if since == Some(epoch) {
            return;
        }
        let publishable = match &mut self.bindings {
            Some(bindings) => bindings.retain(kernel, facts, since, check),
            None => match check {
                AdmissionCheck::Committed => return,
                AdmissionCheck::Published { .. } => true,
                AdmissionCheck::Walked { publishable } => publishable,
            },
        };
        self.remember(kernel, publishable);
    }

    fn remember(&mut self, kernel: &Kernel, publishable: bool) {
        self.publishable = publishable;
        self.stamp = Some((
            kernel.arena().allocation_stamp().0.clone(),
            kernel.incarnation(),
            kernel.epoch(),
        ));
    }
}

impl Host {
    pub fn new(session: u64) -> Result<Self, String> {
        let mut host = Self::unrouted(session, RECEIPTS)?;
        host.walk_coverage = true;
        Ok(host)
    }
    pub fn publishing(session: u64, publish: Publish) -> Result<Self, String> {
        let mut host = Self::unrouted(session, publish)?;
        host.select_input_bindings();
        Ok(host)
    }
    #[doc(hidden)]
    pub fn unrouted(session: u64, publish: Publish) -> Result<Self, String> {
        Ok(Self {
            session,
            scene: Producer::new(session, 1)?,
            publish,
            flight: false,
            composing: BTreeMap::new(),
            input: Default::default(),
            walk_coverage: false,
            #[cfg(exact_native)]
            dialog_popovers: false,
            #[cfg(debug_assertions)]
            stamp_checks: Default::default(),
            #[cfg(all(exact_native, debug_assertions))]
            input_work: Default::default(),
        })
    }
    #[doc(hidden)]
    pub fn select_input_bindings(&mut self) {
        let admission = self.input.get_mut();
        admission.bindings = Some(Box::<InputBindings>::default());
        admission.stamp = None;
        self.walk_coverage = false;
    }
    #[doc(hidden)]
    pub fn use_walk_coverage(&mut self) {
        self.walk_coverage = true;
    }

    /// Retain live input facts after a settled kernel commit.
    pub fn retain(&mut self, kernel: &Kernel) {
        self.retain_with(kernel, &Facts::default());
    }

    pub fn retain_with(&mut self, kernel: &Kernel, facts: &Facts) {
        #[cfg(exact_native)]
        let facts = &self.dialog_facts(*facts);
        self.composing
            .retain(|&node, (g, ..)| kernel.node(node).is_some_and(|n| n.key.generation == *g));
        let admission = self.input.get_mut();
        if admission.bindings.is_some() && self.scene.snapshot().header.revision != 0 {
            admission.retain(kernel, facts, AdmissionCheck::Committed);
        }
    }

    /// A later phase can refuse after changing the kernel without a receipt.
    #[doc(hidden)]
    pub fn forget_input_stamp(&mut self) {
        self.input.get_mut().stamp = None;
    }

    fn stale(&self, state: &Admission, kernel: &Kernel, _facts: &Facts) -> bool {
        let stale = state.since(kernel) != Some(kernel.epoch());
        #[cfg(debug_assertions)]
        if state.bindings.is_some() {
            if _facts.input_seed == Facts::STALE_BINDINGS {
                return false;
            }
            if !stale {
                self.stamp_checks.update(|count| count + 1);
            }
        }
        stale
    }

    #[cold]
    fn current(&self, kernel: &Kernel, facts: &Facts, refresh: bool) -> Result<Producer, String> {
        let mut current = Producer::new(self.session, 1)?;
        let result = self.walk(kernel, facts).and_then(|tables| {
            #[cfg(all(exact_native, debug_assertions))]
            let tables = self.count_temporary_build(tables);
            current.walked(tables)
        });
        if refresh {
            self.input.borrow_mut().retain(
                kernel,
                facts,
                AdmissionCheck::Walked {
                    publishable: result.is_ok(),
                },
            );
        }
        result.map(|_| current)
    }

    #[cfg(debug_assertions)]
    pub fn binding_stamp_checks(&self) -> usize {
        self.stamp_checks.get()
    }
    pub fn walk(&self, kernel: &Kernel, facts: &Facts) -> Result<Tables, String> {
        #[cfg(exact_native)]
        let facts = &self.dialog_facts(*facts);
        #[cfg(all(exact_native, debug_assertions))]
        self.count_walk();
        let mut tables = exact_scene::walk(kernel, facts)?;
        for (&node, (generation, _, text)) in &self.composing {
            if kernel
                .node(node)
                .is_some_and(|n| n.key.generation == *generation)
            {
                if let Some((_, value)) = tables.sides.texts.get_mut(&u64::from(node)) {
                    value.clone_from(text);
                }
            }
        }
        Ok(tables)
    }
    #[cfg(all(exact_native, debug_assertions))]
    #[doc(hidden)]
    pub fn counted_input_oracle(&self, kernel: &Kernel, facts: &Facts) -> Result<Snapshot, String> {
        let mut current = Snapshot::default();
        let r = Producer::new(self.session, 1)?
            .next(self.count_temporary_build(self.walk(kernel, facts)?))?
            .expect("fresh scene");
        current.apply(&r)?;
        Ok(current)
    }
    pub fn shown(
        &self,
        revision: u64,
        generation: u32,
        input: Event,
        kernel: &Kernel,
        facts: &Facts,
    ) -> Result<Event, Verdict> {
        let (node, gate) = match &input {
            Event::Press { node } => (*node, LiveInput::Press),
            Event::Text { node, .. } => (*node, LiveInput::Text),
            _ => return Err(Verdict::Dropped),
        };
        let target = Target::new(revision, node, generation);
        let reader = self.scene.snapshot().admission(kernel, facts);
        if reader.resolve(&target).is_err() {
            return Err(Verdict::Dropped);
        }
        let state = self.input.borrow();
        let stale = self.stale(&state, kernel, facts);
        let walked = self.walk_coverage
            && (!facts.visits.is_empty()
                || (cfg!(exact_native)
                    && [
                        exact_kernel::PropId::NavigationKey,
                        exact_kernel::PropId::NavigationBar,
                        exact_kernel::PropId::NavigationScroll,
                    ]
                    .into_iter()
                    .any(|id| kernel.has_prop(id))));
        let live = if stale || walked {
            drop(state);
            self.current(kernel, facts, stale)
                .and_then(|current| {
                    current
                        .snapshot()
                        .resolve(&Target::new(0, node, generation))
                })
                .is_ok()
        } else {
            state.publishable && live_target(&reader, target, gate, state.bindings.as_deref())
        };
        if !live {
            return Err(Verdict::Dropped);
        }
        Ok(input)
    }
    /// On consumption, the stamp matches this publisher's current revision and the node's live generation.
    pub fn observed(
        &mut self,
        o: Observation,
        value: &[u8],
        kernel: &Kernel,
        facts: &Facts,
    ) -> Result<Option<Event>, Verdict> {
        if o.session != self.session {
            return Err(Verdict::WrongSession);
        }
        #[cfg(exact_native)]
        let publication_generation = self.scene.generation();
        #[cfg(not(exact_native))]
        let publication_generation = 1;
        if o.generation != publication_generation {
            return Err(Verdict::StaleGeneration);
        }
        let target = Target::new(o.revision, o.node, o.node_generation);
        let reader = self.scene.snapshot().admission(kernel, facts);
        if o.revision != reader.revision() {
            return Err(Verdict::Dropped);
        }
        let (Some(kind), Some(phase)) = (Observed::of(o.kind), Phase::of(o.phase)) else {
            return Err(Verdict::Dropped);
        };
        // Value and composition observations resolve the held node, including its generation.
        let held = match kind {
            Observed::Composition | Observed::Value => reader.resolve(&target).is_ok(),
            _ => reader.held_generation(o.node) == Some(o.node_generation),
        };
        if !held {
            return Err(Verdict::Dropped);
        }
        let state = self.input.borrow();
        let live = if self.stale(&state, kernel, facts) {
            drop(state);
            self.current(kernel, facts, true).is_ok_and(|current| {
                current
                    .snapshot()
                    .item(o.node)
                    .is_some_and(|item| item.node.generation == o.node_generation)
            })
        } else {
            state.publishable && live_target(&reader, target, LiveInput::Observation, None)
        };
        if !live {
            return Err(Verdict::Dropped);
        }
        let text = value
            .get(o.value_offset as usize..)
            .and_then(|v| v.get(..o.value_count as usize))
            .and_then(|v| std::str::from_utf8(v).ok())
            .ok_or(Verdict::Dropped)?;
        match kind {
            Observed::Composition | Observed::Value => {
                if let Some((g, interaction, _)) = self.composing.get(&o.node) {
                    if (*g, *interaction) != (o.node_generation, o.interaction) {
                        return Err(Verdict::Dropped);
                    }
                }
                if kind == Observed::Composition && matches!(phase, Phase::Began | Phase::Changed) {
                    let held = reader.held_text(o.node).unwrap_or_default().to_owned();
                    self.composing.entry(o.node).or_insert((
                        o.node_generation,
                        o.interaction,
                        held,
                    ));
                } else {
                    if kind == Observed::Composition {
                        self.composing.remove(&o.node);
                    }
                    if phase != Phase::Cancelled {
                        return Ok(Some(Event::Text {
                            node: o.node,
                            text: text.into(),
                        }));
                    }
                }
            }
            Observed::Navigation if phase == Phase::Completed => return Ok(Some(Event::Back)),
            Observed::Scroll if phase != Phase::Cancelled => {
                let offset = text.parse::<f64>().map_err(|_| Verdict::Dropped)?;
                if !offset.is_finite() {
                    return Err(Verdict::Dropped);
                }
                return Ok(Some(Event::Scroll {
                    node: o.node,
                    motion: ScrollMotion::Offset(offset),
                    position: None,
                }));
            }
            _ => {}
        }
        Ok(None)
    }
    fn identity(&self, shown: Acknowledgement) -> Result<(), Verdict> {
        if shown.session != self.session {
            return Err(Verdict::WrongSession);
        }
        #[cfg(exact_native)]
        let generation = self.scene.generation();
        #[cfg(not(exact_native))]
        let generation = 1;
        if shown.generation != generation {
            return Err(Verdict::StaleGeneration);
        }
        Ok(())
    }
    pub fn acknowledge(&mut self, shown: Acknowledgement) -> Verdict {
        if let Err(v) = self.identity(shown) {
            return v;
        }
        if self.scene.acknowledge(&shown).is_err() {
            return Verdict::OutOfOrder;
        }
        self.flight = shown.revision != self.scene.snapshot().header.revision;
        Verdict::Accepted
    }
    pub fn refuse(&mut self, shown: Acknowledgement) -> Verdict {
        if let Err(v) = self.identity(shown) {
            return v;
        }
        if !self.flight || shown.revision != self.scene.snapshot().header.revision {
            return Verdict::OutOfOrder;
        }
        self.scene.refused();
        self.flight = false;
        Verdict::Accepted
    }
    pub fn in_flight(&self) -> bool {
        self.flight
    }
    pub fn next(&mut self, kernel: &Kernel, facts: &Facts) -> Result<Option<Revision>, String> {
        #[cfg(exact_native)]
        let facts = &self.dialog_facts(*facts);
        if self.flight {
            return Ok(None);
        }
        let first =
            self.input.get_mut().bindings.is_some() && self.scene.snapshot().header.revision == 0;
        let revision = (self.publish)(self, kernel, facts)?;
        if let Some(published) = &revision {
            self.flight = true;
            let admission = self.input.get_mut();
            if first {
                let all_records =
                    published.header.whole != 0 && published.nodes.len() == kernel.live_count();
                admission.retain(kernel, facts, AdmissionCheck::Published { all_records });
            } else if admission.bindings.is_none() {
                admission.remember(kernel, true);
            }
        }
        Ok(revision)
    }

    pub fn session(&self) -> u64 {
        self.session
    }

    #[cfg(all(exact_native, debug_assertions))]
    fn count_walk(&self) {
        self.input_work
            .update(|[walks, builds]| [walks + 1, builds]);
    }

    #[cfg(all(exact_native, debug_assertions))]
    fn count_temporary_build(&self, tables: Tables) -> Tables {
        self.input_work
            .update(|[walks, builds]| [walks, builds + 1]);
        tables
    }

    #[cfg(all(exact_native, debug_assertions))]
    pub fn input_work(&self) -> [usize; 2] {
        self.input_work.get()
    }

    #[cfg(exact_native)]
    /// The newest publication held by the producer, including an in-flight revision.
    pub fn snapshot(&self) -> &exact_scene::Snapshot {
        self.scene.snapshot()
    }
}

pub use web_entry::web_entry_url;

/// Selected with the router link so a core host links no URL codec.
pub type Url = fn(&exact_plan::Plan, Option<&str>) -> Result<String, Refusal>;
/// `None` validates the plan's table at construction; `Some` opens a URL.
pub fn canonical_url(plan: &exact_plan::Plan, raw: Option<&str>) -> Result<String, Refusal> {
    use exact_location::*;
    let bad = || Refusal {
        reason: Reason::Table,
        detail: "router parameter declaration".into(),
        fix: "supply the router's typed Params record",
    };
    let mut ty = plan.slot(plan.router.ok_or_else(bad)?).ty;
    for name in ["tabs", "stack", "params"] {
        let fields = plan.type_(ty).fields;
        let field = fields
            .iter()
            .map(|id| plan.field(id))
            .find(|f| plan.str(f.name) == name);
        ty = field.ok_or_else(bad)?.ty;
        if name != "params" {
            ty = plan.type_(ty).elem.ok_or_else(bad)?;
        }
    }
    let declared = plan.type_(ty).fields;
    let params: Vec<Vec<_>> = plan
        .routes
        .iter()
        .map(|r| {
            plan.str(r.pattern)
                .split('/')
                .filter_map(|s| s.strip_prefix(':'))
                .filter(|n| declared.iter().any(|f| plan.str(plan.field(f).name) == *n))
                .map(|name| (name, true))
                .chain(plan.query_params.iter().map(|q| (plan.str(q.name), false)))
                .map(|(name, required)| Param {
                    name,
                    kind: Kind::Text,
                    required,
                })
                .collect()
        })
        .collect();
    let rows: Vec<_> = plan
        .routes
        .iter()
        .zip(&params)
        .filter(|(r, _)| !r.notfound)
        .map(|(r, params)| Route {
            name: plan.str(r.name),
            pattern: plan.str(r.pattern),
            params,
            places: &[Place::Main],
            contexts: &[],
            default_context: None,
            outlets: &[],
            parent: r.parent.map(|p| plan.str(plan.routes[p.0 as usize].name)),
            presentation: Presentation::Column,
        })
        .collect();
    let table = Routes::new(&rows)?;
    let Some(url) = raw else {
        return Ok(String::new());
    };
    match table.open(url) {
        Ok(value) => table.url(&value),
        Err(error) if error.reason == Reason::UnknownRoute => {
            let Some(i) = plan.routes.iter().position(|r| r.notfound) else {
                return Err(error);
            };
            let rows = [Route {
                name: "notfound",
                pattern: "/",
                params: &params[i],
                parent: None,
                ..rows.first().ok_or_else(bad)?.clone()
            }];
            Routes::new(&rows)?.unmatched_url(url)
        }
        Err(error) => Err(error),
    }
}

/// A styled host receives the complete kernel request without flattening its runs.
pub struct StyledMeasure(pub Rc<dyn StyledPlatform>);
impl TextMeasurer for StyledMeasure {
    fn measure(&mut self, request: &TextMeasureRequest<'_>) -> TextMetrics {
        let m = self.0.measure(request);
        TextMetrics {
            width: m.width,
            height: m.height,
            first_baseline: Some(m.baseline),
            pending: false,
        }
    }
}

#[cfg(exact_native)]
impl Host {
    /// Follow an unchanged scene with a revision that orders a presentation effect.
    #[doc(hidden)]
    pub fn effect_revision(&mut self) -> Result<Revision, String> {
        let revision = self.scene.effect_revision()?;
        self.flight = true;
        Ok(revision)
    }

    fn dialog_facts<'a>(&self, facts: Facts<'a>) -> Facts<'a> {
        Facts {
            dialog_popovers: self.dialog_popovers,
            ..facts
        }
    }

    #[doc(hidden)]
    pub fn enable_dialog_popovers(&mut self) {
        self.dialog_popovers = true;
    }

    /// The first live entry and its outlet for a committed visit.
    #[doc(hidden)]
    pub fn live_navigation_binding(
        &self,
        visit: u64,
        kernel: &Kernel,
        facts: &Facts,
    ) -> Option<(u32, u32)> {
        let mut admission = self.input.borrow_mut();
        admission.retain(
            kernel,
            &self.dialog_facts(*facts),
            AdmissionCheck::Committed,
        );
        admission.bindings.as_ref()?.visit_binding(visit)
    }

    /// A new presenter starts without the candidate's replayed presentation.
    #[doc(hidden)]
    pub fn republish_after_replay(&mut self) {
        self.scene.refused();
        self.flight = false;
    }

    /// Select a construction-scoped generation before publishing a scene.
    #[doc(hidden)]
    pub fn select_generation(&mut self, generation: u32) -> Result<(), String> {
        if self.scene.snapshot().header.revision != 0 || self.flight {
            return Err("select a scene generation before the first publication".into());
        }
        self.scene = Producer::new(self.session, generation)?;
        Ok(())
    }
}
