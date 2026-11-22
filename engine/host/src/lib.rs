//! The host seam over the kernel (LLP 1172.023.000 R13, R14).
#![forbid(unsafe_code)]
mod web_entry;
use exact_engine_api::*;
use exact_kernel::{AxisOffer, Kernel, TextMeasureRequest, TextMeasurer, TextMetrics};
use exact_scene::{Facts, Observed, Phase, Producer, Revision, Snapshot, Tables, Target, Text};
use std::{collections::BTreeMap, rc::Rc};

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
    #[cfg(all(exact_native, debug_assertions))]
    input_work: std::cell::Cell<[usize; 2]>,
}
impl Host {
    pub fn new(session: u64) -> Result<Self, String> {
        Self::publishing(session, RECEIPTS)
    }
    pub fn publishing(session: u64, publish: Publish) -> Result<Self, String> {
        Ok(Self {
            session,
            scene: Producer::new(session, 1)?,
            publish,
            flight: false,
            composing: BTreeMap::new(),
            #[cfg(all(exact_native, debug_assertions))]
            input_work: Default::default(),
        })
    }
    pub fn retain(&mut self, kernel: &Kernel) {
        self.composing
            .retain(|&node, (g, ..)| kernel.node(node).is_some_and(|n| n.key.generation == *g));
    }
    pub fn walk(&self, kernel: &Kernel, facts: &Facts) -> Result<Tables, String> {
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
    fn current(&self, kernel: &Kernel, facts: &Facts) -> Result<Snapshot, String> {
        let mut current = Snapshot::default();
        let r = Producer::new(self.session, 1)?
            .next(
                #[cfg(all(exact_native, debug_assertions))]
                self.count_temporary_build(self.walk(kernel, facts)?),
                #[cfg(not(all(exact_native, debug_assertions)))]
                self.walk(kernel, facts)?,
            )?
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
        let node = match &input {
            Event::Press { node } | Event::Text { node, .. } => *node,
            _ => return Err(Verdict::Dropped),
        };
        let target = Target::new(revision, node, generation);
        let current = Target::new(0, node, generation);
        if self.scene.snapshot().resolve(&target).is_err()
            || self
                .current(kernel, facts)
                .and_then(|s| s.resolve(&current))
                .is_err()
        {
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
        if o.generation != 1 {
            return Err(Verdict::StaleGeneration);
        }
        let generation = |s: &Snapshot| s.item(o.node).map(|i| i.node.generation);
        if o.revision != self.scene.snapshot().header.revision
            || generation(self.scene.snapshot()) != Some(o.node_generation)
            || self
                .current(kernel, facts)
                .ok()
                .as_ref()
                .and_then(generation)
                != Some(o.node_generation)
        {
            return Err(Verdict::Dropped);
        }
        let (Some(kind), Some(phase)) = (Observed::of(o.kind), Phase::of(o.phase)) else {
            return Err(Verdict::Dropped);
        };
        let text = value
            .get(o.value_offset as usize..)
            .and_then(|v| v.get(..o.value_count as usize))
            .and_then(|v| std::str::from_utf8(v).ok())
            .ok_or(Verdict::Dropped)?;
        match kind {
            Observed::Composition | Observed::Value => {
                let target = Target::new(o.revision, o.node, o.node_generation);
                self.scene
                    .snapshot()
                    .resolve(&target)
                    .map_err(|_| Verdict::Dropped)?;
                if let Some((g, interaction, _)) = self.composing.get(&o.node) {
                    if (*g, *interaction) != (o.node_generation, o.interaction) {
                        return Err(Verdict::Dropped);
                    }
                }
                if kind == Observed::Composition && matches!(phase, Phase::Began | Phase::Changed) {
                    let held = self
                        .scene
                        .snapshot()
                        .row::<Text>(o.node)
                        .map_or(String::new(), |(_, t)| t.clone());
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
        if shown.generation != 1 {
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
        if self.flight {
            return Ok(None);
        }
        let revision = (self.publish)(self, kernel, facts)?;
        if revision.is_some() {
            self.flight = true;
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
    pub fn snapshot(&self) -> &Snapshot {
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
