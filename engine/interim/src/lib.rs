//! Interim [`Engine`] over the copied runner, retired by the shell (README).
#![forbid(unsafe_code)]
mod build;
mod checked;
pub use checked::checked as checked_router;
mod input;
pub use input::Selected;
mod record;
pub use record::{Declaration, Detail, Place};
mod why;
pub use why::Exclusion;
#[cfg(test)]
mod token_tests;
#[cfg(test)]
mod why_tests;
pub use build::{Compiled, DEFAULT_VIEWPORT};
#[path = "host.rs"]
mod layout;
use exact_engine_api::*;
use exact_engine_host as host;
use exact_kernel::Kernel;
use exact_location::Reason;
use exact_plan::{Plan, Value};
use exact_runner::runner::{router::Routing, ControlValue, Event as Raw, RunnerError};
pub use exact_runner::RunnerLinks as Links;
use exact_runner::{
    agent, DataError, DataSource, FailureKind as RunnerFailure, Outcome, RequestOut, Response,
    Runner,
};
use exact_scene::{Facts, Tables};
pub use host::{Publish, RECEIPTS, WALK};
use serde_json::Value as Json;
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
#[doc = "The links and publisher a host's registry selected; links alone publish from receipts.\nA registry's router link is [`checked_router`], as is the router of links given alone."]
pub struct Linked(pub Links, pub Publish);
impl From<Links> for Linked {
    fn from(links: Links) -> Self {
        let router = links.router.and(Some(checked_router as RouterLink));
        Self(Links { router, ..links }, RECEIPTS)
    }
}
type RouterLink = fn(&Plan) -> Result<Option<Box<dyn Routing>>, RunnerError>;
pub struct Declared;
impl DataSource for Declared {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }
}
#[doc = "The interim's data source: [`Declared`] for a plan whose sources the runner answers itself,\nor one for a plan with app sources (LLP 1172.005 E20). A host picks it by constructor, from\nthe plan ([`Interim::app_sources`]), so a host whose plan has none links no other."]
pub trait Answering: DataSource + Sized + TicketHistory {
    #[doc = "Whether this source issues calls; the hooks below run only where it does, so the engine\nover [`Declared`] compiles to what it was before them."]
    const CALLS: bool;
    fn fresh() -> Self;
    /// Whether the runner's request is an app call this source asked; it is then released.
    fn issued(&mut self, out: &RequestOut) -> bool;
    /// Released calls, in order: ticket, target, source and arguments.
    fn released(&mut self) -> Vec<(Ticket, String, String, Vec<u8>)>;
    /// What the runner parses for `reply` to `ticket`, or why the reply does not fit its work.
    fn land(&mut self, plan: &Plan, ticket: Ticket, reply: Reply) -> Result<Outcome, String>;
    /// The turn's writes beyond the plan's slots: each resource an answer landed in.
    fn wrote(runner: &mut Runner<Self>, writes: &mut Vec<Write>);
}
impl Answering for Declared {
    const CALLS: bool = false;
    #[inline(always)]
    fn fresh() -> Self {
        Declared
    }
    #[inline(always)]
    fn issued(&mut self, _: &RequestOut) -> bool {
        false
    }
    fn released(&mut self) -> Vec<(Ticket, String, String, Vec<u8>)> {
        vec![]
    }
    fn land(&mut self, _: &Plan, _: Ticket, reply: Reply) -> Result<Outcome, String> {
        http(reply)
    }
    #[inline(always)]
    fn wrote(_: &mut Runner<Self>, _: &mut Vec<Write>) {}
}
pub fn http(reply: Reply) -> Result<Outcome, String> {
    let kind = |kind| match kind {
        FailureKind::Network => RunnerFailure::Network,
        FailureKind::Timeout => RunnerFailure::Timeout,
        FailureKind::Refused => RunnerFailure::Refused,
        FailureKind::Status | FailureKind::Decode => RunnerFailure::Unsupported,
    };
    Ok(match reply {
        Reply::Response {
            status,
            headers,
            body,
        } => Outcome::Response(Response {
            status,
            headers,
            body,
        }),
        Reply::Failed { kind: k, message } => Outcome::Failed {
            kind: kind(k),
            message,
        },
        Reply::Called(_) => return Err("an app call's answer was delivered to HTTP work".into()),
        #[cfg(exact_canvas_draw)]
        Reply::Drawn(_) => return Err("a canvas draw's answer was delivered to HTTP work".into()),
    })
}
/// The engine over a plan with app sources, `S` issuing them as calls.
pub struct Calling<S: Answering>(Interim<S>);
impl<S: Answering> std::ops::Deref for Calling<S> {
    type Target = Interim<S>;
    fn deref(&self) -> &Interim<S> {
        &self.0
    }
}
impl<S: Answering> std::ops::DerefMut for Calling<S> {
    fn deref_mut(&mut self) -> &mut Interim<S> {
        &mut self.0
    }
}
impl<S: Answering> Calling<S> {
    pub fn new(
        plan: &[u8],
        session: u64,
        host: Box<dyn Platform>,
        viewport: Viewport,
        links: impl Into<Linked>,
    ) -> Result<Self, String> {
        Interim::calling(plan, session, host, viewport, links).map(Self)
    }
    fn interim(&mut self) -> &mut Interim<S> {
        &mut self.0
    }
    fn input_event(&mut self, event: Event, within: bool) -> Verdict {
        self.0.input_event(event, within)
    }
    pub fn scrollable(&self) -> Vec<Node> {
        self.0.scrollable()
    }
    /// Construct from an app directory's source, as [`Interim::new`] does.
    pub fn from_app(app: &Path, session: u64) -> Result<Self, String> {
        Interim::new(app, session).map(Self)
    }
    /// Construct from an app compiled once, as [`Interim::compiled`] does.
    pub fn compiled(app: &Compiled, session: u64) -> Result<Self, String> {
        Interim::compiled(app, session).map(Self)
    }
    /// The data source, once the app is open.
    pub fn source(&self) -> Option<&S> {
        self.runner.as_ref().map(Runner::data_ref)
    }
}
impl<S: Answering> Calls for Calling<S> {
    fn take_calls(&mut self) -> Vec<Call<Capability>> {
        let session = self.session;
        let Some(runner) = self.runner.as_mut() else {
            return vec![];
        };
        let call = |(ticket, target, source, args)| {
            let capability = capability(session, ticket);
            Call {
                capability,
                target,
                source,
                args,
            }
        };
        runner.data().released().into_iter().map(call).collect()
    }
}
#[derive(Clone, Debug)]
pub struct Capability(CapabilityInfo);
fn capability(session: u64, ticket: Ticket) -> Capability {
    let kind = exact_model::Kind::OneShot;
    Capability(CapabilityInfo {
        ticket,
        session,
        generation: 1,
        owner: 0,
        kind,
    })
}
const QUEUE_BOUND: usize = 16;
#[doc = "The plan's input part: a posted scroll or clock, or (`within` a turn) a scroll an\nobservation resolved to."]
type Input<S> = fn(&mut Interim<S>, Event, bool) -> Verdict;
type Edit<S> = fn(&mut Interim<S>, String, String) -> Result<Answered, Verdict>;
pub struct Interim<S: Answering = Declared> {
    app: PathBuf,
    session: u64,
    plan: Plan,
    links: Links,
    input: Input<S>,
    canonical: Option<host::Url>,
    map: Option<Box<build::Sites>>,
    edit: Option<Edit<S>>,
    measure: Box<dyn Fn() -> Box<dyn exact_kernel::TextMeasurer>>,
    viewport: Viewport,
    runner: Option<Runner<S>>,
    at: Ledger,
    scene: host::Host,
    declarations: record::Declarations,
    #[cfg(exact_native)]
    native_decision: exact_scene::NativeDecision,
    #[cfg(exact_canvas_draw)]
    draw_surfaces: Option<drawing::Selection>,
    #[cfg(all(exact_canvas_draw, exact_native, debug_assertions))]
    draw_native_visits: std::cell::Cell<[usize; 2]>,
    #[cfg(exact_native)]
    initial_insets: SafeAreaInsets,
}
#[derive(Default)]
struct Ledger {
    files: Vec<PathBuf>,
    queue: VecDeque<Event>,
    issued: BTreeMap<Ticket, Verdict>,
    work: Vec<Work<Capability>>,
    cancelled: Vec<Ticket>,
    turns: Vec<Turn>,
    url: String,
    top: u64,
    visits: Vec<(u64, String)>,
    routes: Vec<(u64, u32)>,
    #[cfg(exact_native)]
    presented: Option<presented_stack::Selection>,
    details: Vec<Detail>,
    refusal: Option<String>,
    scrolls: BTreeMap<Node, f64>,
}
impl Interim<Declared> {
    /// The optional links selected by a delivered plan, before construction.
    pub fn required_links(bytes: &[u8]) -> Result<Links, String> {
        Ok(Links::required(
            &Plan::decode(bytes).map_err(|e| e.to_string())?,
        ))
    }
    /// Construct from a delivered plan, without compiling or loading source files.
    pub fn from_plan(
        plan: &[u8],
        session: u64,
        host: Box<dyn Platform>,
        viewport: Viewport,
        links: impl Into<Linked>,
    ) -> Result<Self, String> {
        Self::from_plan_inputs::<true>(plan, session, host, viewport, links)
    }
    /// The host's build chooses inputs from the plan before linking this constructor.
    pub fn from_plan_inputs<const INPUTS: bool>(
        plan: &[u8],
        session: u64,
        host: Box<dyn Platform>,
        viewport: Viewport,
        links: impl Into<Linked>,
    ) -> Result<Self, String> {
        Self::calling_with_input(
            plan,
            session,
            host,
            viewport,
            links,
            if INPUTS {
                Self::input
            } else {
                |_, _, _| Verdict::AppRefused
            },
        )
    }
    /// Plans select the two input handlers at build time, like their app sources and router.
    pub fn required_inputs(bytes: &[u8]) -> Result<bool, String> {
        let plan = Plan::decode(bytes).map_err(|e| e.to_string())?;
        Ok(!plan.timers.is_empty()
            || plan.nodes.iter().any(|n| {
                matches!(
                    exact_kernel::NodeType::from_wire(n.node_type),
                    Some(exact_kernel::NodeType::List | exact_kernel::NodeType::ScrollView)
                )
            }))
    }
    /// A styled platform receives every resolved run and paragraph fact.
    pub fn from_styled_plan(
        plan: &[u8],
        session: u64,
        platform: Box<dyn StyledPlatform>,
        viewport: Viewport,
        links: impl Into<Linked>,
    ) -> Result<Self, String> {
        Self::from_styled_plan_inputs::<true>(plan, session, platform, viewport, links)
    }
    pub fn from_styled_plan_inputs<const INPUTS: bool>(
        plan: &[u8],
        session: u64,
        platform: Box<dyn StyledPlatform>,
        viewport: Viewport,
        links: impl Into<Linked>,
    ) -> Result<Self, String> {
        let platform: std::rc::Rc<dyn StyledPlatform> = platform.into();
        Self::planned(
            Plan::decode(plan).map_err(|e| e.to_string())?,
            session,
            Box::new(move || Box::new(host::StyledMeasure(platform.clone()))),
            viewport,
            links.into(),
            if INPUTS {
                Self::input
            } else {
                |_, _, _| Verdict::AppRefused
            },
        )
    }
    #[doc = "The plan's app sources: rows no `fetches` or `modules` row answers and the runner does not\nown. A host with none constructs this engine; one with any, [`Calling`] over a source\nthat answers them as calls."]
    pub fn app_sources(bytes: &[u8]) -> Result<Vec<String>, String> {
        let plan = Plan::decode(bytes).map_err(|e| e.to_string())?;
        Ok(app_sources(&plan))
    }
    /// [`Interim::app_sources`] of the plan this engine runs.
    pub fn own_app_sources(&self) -> Vec<String> {
        app_sources(&self.plan)
    }
}
fn app_sources(plan: &Plan) -> Vec<String> {
    let names = plan.sources.iter().map(|s| plan.str(s.name));
    let app = |n: &&str| {
        plan.fetch_named(n).is_none()
            && plan.module_named(n).is_none()
            && !exact_plan::runner_owned_source(n)
    };
    names.filter(app).map(String::from).collect()
}
impl<S: Answering> Interim<S> {
    fn input_event(&mut self, event: Event, within: bool) -> Verdict {
        (self.input)(self, event, within)
    }
    #[inline(always)]
    fn interim(&mut self) -> &mut Self {
        self
    }
    fn calling(
        plan: &[u8],
        session: u64,
        host: Box<dyn Platform>,
        viewport: Viewport,
        links: impl Into<Linked>,
    ) -> Result<Self, String> {
        Self::calling_with_input(plan, session, host, viewport, links, Self::input)
    }
    fn calling_with_input(
        plan: &[u8],
        session: u64,
        host: Box<dyn Platform>,
        viewport: Viewport,
        links: impl Into<Linked>,
        input: Input<S>,
    ) -> Result<Self, String> {
        let plan = Plan::decode(plan).map_err(|e| e.to_string())?;
        let host: std::rc::Rc<dyn Platform> = host.into();
        Self::planned(
            plan,
            session,
            Box::new(move || Box::new(host::Measure(host.clone()))),
            viewport,
            links.into(),
            input,
        )
    }
    fn planned(
        plan: Plan,
        session: u64,
        measure: Box<dyn Fn() -> Box<dyn exact_kernel::TextMeasurer>>,
        viewport: Viewport,
        Linked(links, publish): Linked,
        input: Input<S>,
    ) -> Result<Self, String> {
        links.check(&plan)?;
        if !host::valid(viewport) {
            return Err("supply a positive finite viewport and font".into());
        }
        let canonical = links
            .router
            .filter(|_| plan.router.is_some())
            .map(|_| host::canonical_url as host::Url);
        if let Some(url) = canonical {
            url(&plan, None).map_err(|e| e.to_string())?;
        }
        Ok(Self {
            canonical,
            input,
            app: PathBuf::new(),
            session,
            plan,
            links,
            map: None,
            edit: None,
            measure,
            viewport,
            runner: None,
            at: Ledger::default(),
            scene: host::Host::publishing(session, publish)?,
            declarations: Default::default(),
            #[cfg(exact_native)]
            native_decision: Default::default(),
            #[cfg(exact_canvas_draw)]
            draw_surfaces: None,
            #[cfg(all(exact_canvas_draw, exact_native, debug_assertions))]
            draw_native_visits: Default::default(),
            #[cfg(exact_native)]
            initial_insets: SafeAreaInsets::default(),
        })
    }
    pub fn walk(&self) -> Result<Option<Tables>, String> {
        let facts = Facts {
            visits: &self.at.visits,
            routes: &self.at.routes,
            ..Facts::default()
        };
        let Some(runner) = &self.runner else {
            return Ok(None);
        };
        #[cfg(exact_native)]
        let pressed = self.native_pressed();
        #[cfg(exact_native)]
        let facts = Facts {
            pressed: Some(&|id| pressed.contains(&id)),
            ..presented_stack::facts(&self.at, facts)
        };
        self.scene.walk(runner.kernel(), &facts).map(Some)
    }
    pub fn posted(&mut self) -> &mut VecDeque<Event> {
        &mut self.at.queue
    }
    fn slots(&self) -> Vec<(String, String)> {
        self.plan
            .slots
            .iter()
            .filter_map(|s| {
                let name = self.plan.str(s.name);
                Some((name.into(), json(self.runner.as_ref()?.slot(name)?)))
            })
            .collect()
    }
    // Inlined into each caller, as it was before the engine was generic: a host's code over
    // `Declared` is then the code it was (the same functions at the same sizes).
    #[inline(always)]
    fn turn(&mut self, cause: Cause, act: impl FnOnce(&mut Self) -> Verdict) -> Verdict {
        let before = self.slots();
        let (target, handler) = self.aimed(&cause);
        self.at.refusal = None;
        let verdict = act(self);
        if let Some(runner) = &self.runner {
            self.scene.retain(runner.kernel());
        }
        let (released, cancelled) = self.turn_effects(&cause);
        let assignments = self
            .runner
            .as_mut()
            .map(|r| r.take_assignment_writes())
            .unwrap_or_default();
        let mut writes = self
            .slots()
            .into_iter()
            .filter(|w| !before.contains(w))
            .map(|(slot, value)| Write {
                source: assignments
                    .iter()
                    .rev()
                    .find(|(_, s, v)| {
                        self.plan.str(self.plan.slots[*s as usize].name) == slot && json(v) == value
                    })
                    .and_then(|(pc, _, _)| {
                        self.map.as_ref()?(build::At::Write(*pc), &mut self.at.files)
                    }),
                slot,
                value,
            })
            .collect::<Vec<_>>();
        if S::CALLS {
            if let Some(runner) = self.runner.as_mut() {
                S::wrote(runner, &mut writes);
            }
        }
        if self.map.is_some() {
            let old = |w: &Write| {
                before
                    .iter()
                    .find(|(s, _)| *s == w.slot)
                    .map(|b| b.1.clone())
            };
            self.at.details.push(Detail {
                target,
                handler,
                old: writes.iter().map(old).collect(),
                refusal: self.at.refusal.take(),
            });
        }
        self.at.turns.push(Turn {
            index: self.at.turns.len() as u64,
            cause,
            reads: Vec::new(),
            writes,
            verdict,
            released,
            cancelled,
            url: self.at.url.clone(),
        });
        verdict
    }
    /// Collect the runner's committed effects. The route and its presentation are
    /// published from the same accepted change.
    fn effects(&mut self) -> (Vec<Ticket>, Vec<Ticket>) {
        let at = &mut self.at;
        let (mut released, mut cancelled) = (vec![], vec![]);
        if let Some(runner) = self.runner.as_mut() {
            if let Some(change) = runner.take_router_change() {
                (at.url, at.top) = (change.location(), change.top);
                (at.visits, at.routes) = (change.visits, change.routes);
                #[cfg(exact_native)]
                presented_stack::commit(at, &self.plan, runner);
            }
            for out in runner.take_requests() {
                let ticket = out.ticket;
                let capability = Capability(CapabilityInfo {
                    ticket,
                    session: self.session,
                    generation: 1,
                    owner: 0,
                    kind: exact_model::Kind::OneShot,
                });
                at.issued.insert(ticket, Verdict::Queued);
                released.push(ticket);
                if record::call_issued!(self, runner, out, S) {
                    continue;
                }
                at.work.push(Work {
                    capability,
                    target: out.target,
                    method: out.request.method,
                    url: out.request.url,
                    headers: out.request.headers,
                    body: out.request.body,
                    forced: out.forced,
                });
            }
            for (ticket, status) in &mut at.issued {
                if Self::ticket_cancelled(runner, *ticket, *status) {
                    *status = Verdict::Cancelled;
                    cancelled.push(*ticket);
                }
            }
        }
        Self::keep_cancelled(at, self.runner.as_mut(), record::settled!(self, cancelled));
        (released, cancelled)
    }
    fn texts(&self, node: Node) -> Result<Vec<String>, Verdict> {
        let kernel = self.runner.as_ref().ok_or(Verdict::Ended)?.kernel();
        let (mut stack, mut out) = (vec![node], vec![]);
        while let Some(id) = stack.pop() {
            if let Some(n) = kernel.node(id) {
                for prop in [exact_kernel::PropId::Text, exact_kernel::PropId::Value] {
                    out.extend(
                        n.props
                            .str(prop)
                            .map(|v| agent::shown_value(n.props, v).into()),
                    );
                }
                stack.extend(n.children().into_iter().rev());
            }
        }
        Ok(out)
    }
    fn site(&mut self, node: Node) -> Option<Site> {
        let runner = self.runner.as_ref()?;
        let at = build::At::Node(runner.site_of(node)?.0 .0 as usize);
        let source = self.map.as_ref()?(at, &mut self.at.files)?;
        let style: Json = serde_json::from_str(&agent::node(runner, node)).ok()?;
        let tokens = style["style"]
            .as_object()?
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), v["token"]["text"].as_str()?.into())))
            .collect();
        Some(Site { source, tokens })
    }
}
fn json(value: &Value) -> String {
    let mut out = String::new();
    agent::untyped_json(value, &mut out);
    out
}
fn committed<T>(cause: &mut Option<String>, result: Result<T, RunnerError>) -> Verdict {
    match result {
        Ok(_) => Verdict::Accepted,
        Err(e) => {
            *cause = Some(format!("{e:?}"));
            Verdict::CommitRefused
        }
    }
}
macro_rules! engine {
    ($($head:tt)*) => { $($head)* {
    type Capability = Capability;
    fn info(capability: &Capability) -> CapabilityInfo {
        capability.0.clone()
    }
    fn post(&mut self, event: Event) -> Verdict {
        if self.at.queue.len() == QUEUE_BOUND {
            return Verdict::QueueFull;
        }
        self.at.queue.push_back(event);
        Verdict::Queued
    }
    fn run(&mut self) -> Verdict {
        let Some(event) = self.at.queue.pop_front() else {
            return Verdict::Idle;
        };
        if matches!(event, Event::Clock { .. } | Event::Scroll { .. }) {
            return self.input_event(event, false);
        }
        self.turn(Cause::Event(event.clone()), |me| {
            let facts = me.at.scene_facts();
            let event = match event {
                Event::Shown {
                    revision,
                    generation,
                    input,
                } => {
                    let Some(runner) = &me.runner else {
                        return Verdict::Dropped;
                    };
                    match me
                        .scene
                        .shown(revision, generation, *input, runner.kernel(), &facts)
                    {
                        Ok(e) => e,
                        Err(v) => return v,
                    }
                }
                Event::Observed { record, value } => {
                    let Some(runner) = &me.runner else {
                        return Verdict::Dropped;
                    };
                    match me.scene.observed(record, &value, runner.kernel(), &facts) {
                        Ok(Some(e)) => e,
                        Ok(None) => return Verdict::Accepted,
                        Err(v) => return v,
                    }
                }
                e => e,
            };
            #[cfg(exact_native)]
            if let Event::Native {target,kind,request,value}=event {return me.native_event(target,kind,request,value);}
            let Some(runner) = me.runner.as_mut() else {
                return Verdict::Ended;
            };
            match event {
                #[cfg(exact_native)]
                Event::Native {..} => unreachable!("native input enters its optional door"),
                Event::Press { node } => {
                    committed(&mut me.at.refusal, runner.dispatch(node, Raw::Press))
                }
                Event::Text { node, text } => {
                    let raw = Raw::Input(ControlValue::Text(text));
                    committed(&mut me.at.refusal, runner.dispatch(node, raw))
                }
                Event::Back => committed(&mut me.at.refusal, runner.host_back(me.at.top)),
                e @ (Event::Scroll { .. } | Event::Clock { .. }) => me.input_event(e, true),
                Event::Shown { .. } | Event::Observed { .. } => unreachable!(),
            }
        })
    }
    fn sync(&mut self, question: Question) -> Result<Answered, Verdict> {
        while self.run() != Verdict::Idle {}
        let kernel = self.runner.as_ref().ok_or(Verdict::Ended)?.kernel();
        Ok(match question {
            Question::Find { test_id } => {
                let key = kernel.find_first_by_test_id(&test_id);
                Answered::Node(key.and_then(|k| kernel.node_by_key(k)).map(|n| n.id))
            }
            Question::Text { node } => Answered::Texts(self.texts(node)?),
            Question::Site { node } => Answered::Site(self.site(node).ok_or(Verdict::AppRefused)?),
            Question::Sources => {
                let name =
                    |f: &PathBuf| f.strip_prefix(&self.app).unwrap_or(f).display().to_string();
                Answered::Texts(self.at.files.iter().map(name).collect())
            }
            Question::SetToken { name, value } => {
                return self.edit.ok_or(Verdict::AppRefused)?(self, name, value)
            }
        })
    }
    fn deliver(&mut self, capability: &Capability, reply: Reply) -> Verdict {
        let CapabilityInfo {
            ticket, session, ..
        } = capability.0;
        self.turn(Cause::Deliver(ticket), |me| {
            match me.at.issued.get_mut(&ticket) {
                _ if session != me.session => return Verdict::WrongSession,
                None => return me.past_ticket(ticket),
                Some(status) if *status != Verdict::Queued => return *status,
                Some(status) => *status = Verdict::Consumed,
            }
            let runner = me.runner.as_mut().expect("issued work has a runner");
            let outcome = match runner.data().land(&me.plan, ticket, reply) {
                Ok(outcome) => outcome,
                Err(why) => {
                    // Spent, as a refused commit's completion is (LLP 1172.005 E12): the target
                    // fails with the cause and keeps its last value.
                    let message = why.clone();
                    let failed = Outcome::Failed { kind: RunnerFailure::Unsupported, message };
                    let _ = runner.fulfill(ticket, failed).map(|_| runner.land_then());
                    me.at.refusal = Some(why);
                    return Verdict::CommitRefused;
                }
            };
            // `land_then` advances the runner: it is called once, as before.
            match runner.fulfill(ticket, outcome) {
                Ok(landed) => match (runner.land_then().error, landed) {
                    (Some(e), _) => {
                        me.at.refusal = Some(format!("{e:?}"));
                        Verdict::CommitRefused
                    }
                    (None, None) => Verdict::Cancelled,
                    (None, Some(_)) => Verdict::Accepted,
                },
                result => committed(&mut me.at.refusal, result),
            }
        })
    }
    fn take_work(&mut self) -> Vec<Work<Capability>> {
        std::mem::take(&mut self.at.work)
    }
    fn take_cancelled(&mut self) -> Vec<Ticket> {
        std::mem::take(&mut self.at.cancelled)
    }
    fn resize(&mut self, viewport: Viewport) -> Verdict {
        while self.run() != Verdict::Idle {}
        if !host::valid(viewport) {
            return Verdict::AppRefused;
        }
        self.viewport = viewport;
        self.layout()
            .map_or(Verdict::AppRefused, |_| Verdict::Accepted)
    }
    fn acknowledge(&mut self, shown: Acknowledgement) -> Verdict {
        self.scene.acknowledge(shown)
    }
    fn refuse(&mut self, shown: Acknowledgement) -> Verdict {
        self.scene.refuse(shown)
    }
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        if self.scene.in_flight() {
            return Ok(None);
        }
        self.publication_layout()?;
        let me = self.interim();
        let facts = Facts {
            visits: &me.at.visits,
            routes: &me.at.routes,
            ..Facts::default()
        };
        #[cfg(all(exact_native, not(exact_canvas_draw)))]
        let pressed=me.native_pressed();
        #[cfg(all(exact_native, not(exact_canvas_draw)))]
        let facts=Facts {pressed:Some(&|id|pressed.contains(&id)),..presented_stack::facts(&me.at,facts)};
        #[cfg(all(exact_native, exact_canvas_draw))]
        let bulk = me.draw_surfaces.is_none().then(|| me.native_pressed());
        #[cfg(all(exact_native, exact_canvas_draw))]
        let pressed = |id| match &bulk {
            Some(pressed) => pressed.contains(&id),
            None => me.runner.as_ref().is_some_and(|runner| {
                runner.handlers_of(id).contains(&exact_plan::EventKind::Press)
            }),
        };
        #[cfg(all(exact_native, exact_canvas_draw))]
        let facts = Facts { pressed: Some(&pressed), ..presented_stack::facts(&me.at, facts) };
        me.runner
            .as_ref()
            .map(|r| me.scene.next(r.kernel(), &facts))
            .transpose()
            .map(Option::flatten)
    }
    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        if self.plan.router.is_none() && url == "/" && self.runner.is_some() {
            return Ok(self.at.url.clone());
        }
        let canonical = match self.canonical {
            Some(url_entry) => url_entry(&self.plan, Some(url))?,
            None if url == "/" => url.into(),
            None => {
                return Err(Refusal {
                    reason: Reason::UnknownRoute,
                    detail: url.into(),
                    fix: "open / for a plan without routes",
                })
            }
        };
        let url = canonical.as_str();
        let verdict = self.turn(Cause::Open(url.into()), |me| match me.runner.as_mut() {
            Some(runner) => committed(&mut me.at.refusal, runner.host_go(url)),
            None => {
                #[cfg(exact_canvas_draw)]
                let booted = me.boot_runner(url);
                #[cfg(not(exact_canvas_draw))]
                let kernel = Kernel::new((me.measure)());
                #[cfg(all(not(exact_canvas_draw), exact_native))]
                let kernel = me.boot_with_insets(kernel);
                #[cfg(not(exact_canvas_draw))]
                let booted = Runner::boot_with_delivery_linked(
                    me.links,
                    me.plan.clone(),
                    Answering::fresh(),
                    kernel,
                    None,
                    vec![],
                    Default::default(),
                    exact_runner::Viewport::sized(
                        me.viewport.width as f64,
                        me.viewport.height as f64,
                    ),
                    url,
                );
                me.runner = booted.map(Runner::observing_assignments).ok();
                if me.runner.is_some() && me.plan.router.is_none() {
                    me.at.url = "/".into();
                }
                me.runner
                    .as_ref()
                    .map_or(Verdict::CommitRefused, |_| Verdict::Accepted)
            }
        });
        match verdict {
            Verdict::Accepted => Ok(self.at.url.clone()),
            v => Err(Refusal {
                reason: Reason::Table,
                detail: format!("{v:?}"),
                fix: v.fix(),
            }),
        }
    }
    fn url(&self) -> String {
        self.at.url.clone()
    }
    fn turns(&self, from: u64) -> Vec<Turn> {
        self.at.turns.iter().skip(from as usize).cloned().collect()
    }
} };
}
engine!(impl Engine for Interim);
engine!(impl<S: Answering> Engine for Calling<S>);
#[cfg(exact_native)]
mod viewport;

engine!(impl<const INPUTS: bool> Engine for Selected<INPUTS>);

mod image_access;
mod observe;

mod development;

#[cfg(test)]
#[path = "../tests/completions/identity.rs"]
mod completion_identity;

#[cfg(exact_native)]
mod native;
// The copied runner reads eagerly without tracking dependencies. The checked router supplies
// the canonical URL its commit was admitted with. Committed results retain the refusal cause.
// Both engines share the dispatch body; observations resolve to their input before dispatch.

#[cfg(exact_vectors)]
mod vector_access;

#[cfg(exact_native)]
mod presented_stack;

mod calling_host;

#[cfg(exact_app_calls)]
extern crate self as exact_engine_interim;
#[cfg(exact_app_calls)]
#[path = "../../calls/src/source.rs"]
mod app_sources_catalogue;
#[cfg(exact_app_calls)]
pub use app_sources_catalogue::AppSources;

mod ticket_history;
pub use ticket_history::TicketHistory;

#[cfg(exact_canvas_draw)]
mod drawing;
#[cfg(exact_canvas_draw)]
pub use drawing::{requires_draws, Drawing, DrawingCapability};
