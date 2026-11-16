//! Interim [`Engine`] over the copied runner, retired by the shell (README).
#![forbid(unsafe_code)]
mod build;
mod record;
pub use record::{Declaration, Detail, Place};
#[cfg(test)]
mod token_tests;
pub use build::DEFAULT_VIEWPORT;
#[path = "host.rs"]
mod layout;
use exact_engine_api::*;
use exact_engine_host as host;
use exact_kernel::Kernel;
use exact_location::Reason;
use exact_plan::{Plan, Value};
use exact_runner::runner::{ControlValue, Event as Raw, RunnerError};
pub use exact_runner::RunnerLinks as Links;
use exact_runner::{
    agent, DataError, DataSource, FailureKind as RunnerFailure, Outcome, Response, Runner,
};
use exact_scene::{Facts, Tables};
pub use host::{Publish, RECEIPTS, WALK};
use serde_json::Value as Json;
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
/// The links and publisher a host's registry selected; links alone publish from receipts.
pub struct Linked(pub Links, pub Publish);
impl From<Links> for Linked {
    fn from(links: Links) -> Self {
        Self(links, RECEIPTS)
    }
}
pub struct Declared;
impl DataSource for Declared {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }
}
#[derive(Clone, Debug)]
pub struct Capability(CapabilityInfo);
const QUEUE_BOUND: usize = 16;
type Edit = fn(&mut Interim, String, String) -> Result<Answered, Verdict>;
pub struct Interim {
    app: PathBuf,
    session: u64,
    plan: Plan,
    links: Links,
    canonical: Option<host::Url>,
    map: Option<Box<build::Sites>>,
    edit: Option<Edit>,
    measure: Box<dyn Fn() -> Box<dyn exact_kernel::TextMeasurer>>,
    viewport: Viewport,
    runner: Option<Runner<Declared>>,
    at: Ledger,
    scene: host::Host,
    declarations: record::Declarations,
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
    /// Beside `turns`, where the development source map is installed.
    details: Vec<Detail>,
    /// The runner's cause for the turn in progress, if it refused it.
    refusal: Option<String>,
}
impl Interim {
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
        let plan = Plan::decode(plan).map_err(|e| e.to_string())?;
        let host: std::rc::Rc<dyn Platform> = host.into();
        Self::planned(
            plan,
            session,
            Box::new(move || Box::new(host::Measure(host.clone()))),
            viewport,
            links.into(),
        )
    }
    fn planned(
        plan: Plan,
        session: u64,
        measure: Box<dyn Fn() -> Box<dyn exact_kernel::TextMeasurer>>,
        viewport: Viewport,
        Linked(links, publish): Linked,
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
        })
    }
    pub fn walk(&self) -> Result<Option<Tables>, String> {
        let facts = Facts {
            visits: &self.at.visits,
            ..Facts::default()
        };
        let Some(runner) = &self.runner else {
            return Ok(None);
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
    fn turn(&mut self, cause: Cause, act: impl FnOnce(&mut Self) -> Verdict) -> Verdict {
        let before = self.slots();
        let (target, handler) = self.aimed(&cause);
        self.at.refusal = None;
        let verdict = act(self);
        if let Some(runner) = &self.runner {
            self.scene.retain(runner.kernel());
        }
        let (released, cancelled) = self.effects();
        let assignments = self
            .runner
            .as_mut()
            .map(|r| r.take_assignment_writes())
            .unwrap_or_default();
        let writes = self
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
            // The copied runner evaluates eagerly and keeps no account of what it read.
            reads: Vec::new(),
            writes,
            verdict,
            released,
            cancelled,
            url: self.at.url.clone(),
        });
        verdict
    }
    fn effects(&mut self) -> (Vec<Ticket>, Vec<Ticket>) {
        let at = &mut self.at;
        let (mut released, mut cancelled) = (vec![], vec![]);
        if let Some(runner) = self.runner.as_mut() {
            if let Some(change) = runner.take_router_change() {
                (at.url, at.top) = (
                    self.canonical
                        .map_or_else(
                            || Ok(change.location()),
                            |entry| entry(&self.plan, Some(&change.location())),
                        )
                        .unwrap_or_else(|e| {
                            panic!("router URL `{}` is refused: {e}", change.location())
                        }),
                    change.top,
                );
                at.visits = change.visits;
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
                if *status == Verdict::Queued && !runner.holds(*ticket) {
                    *status = Verdict::Cancelled;
                    cancelled.push(*ticket);
                }
            }
        }
        at.cancelled.extend(&cancelled);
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
/// The verdict for a runner's result, keeping its cause for the turn's detail.
fn committed<T>(cause: &mut Option<String>, result: Result<T, RunnerError>) -> Verdict {
    match result {
        Ok(_) => Verdict::Accepted,
        Err(e) => {
            *cause = Some(format!("{e:?}"));
            Verdict::CommitRefused
        }
    }
}
impl Engine for Interim {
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
        self.turn(Cause::Event(event.clone()), |me| {
            let facts = Facts {
                visits: &me.at.visits,
                ..Facts::default()
            };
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
            let Some(runner) = me.runner.as_mut() else {
                return Verdict::Ended;
            };
            match event {
                Event::Press { node } => {
                    committed(&mut me.at.refusal, runner.dispatch(node, Raw::Press))
                }
                Event::Text { node, text } => {
                    let raw = Raw::Input(ControlValue::Text(text));
                    committed(&mut me.at.refusal, runner.dispatch(node, raw))
                }
                Event::Back => committed(&mut me.at.refusal, runner.host_back(me.at.top)),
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
                None => return Verdict::UnknownCapability,
                Some(status) if *status != Verdict::Queued => return *status,
                Some(status) => *status = Verdict::Consumed,
            }
            let outcome = match reply {
                Reply::Response {
                    status,
                    headers,
                    body,
                } => Outcome::Response(Response {
                    status,
                    headers,
                    body,
                }),
                Reply::Failed { kind, message } => Outcome::Failed {
                    kind: match kind {
                        FailureKind::Network => RunnerFailure::Network,
                        FailureKind::Timeout => RunnerFailure::Timeout,
                        FailureKind::Refused => RunnerFailure::Refused,
                        FailureKind::Status | FailureKind::Decode => RunnerFailure::Unsupported,
                    },
                    message,
                },
            };
            let runner = me.runner.as_mut().expect("issued work has a runner");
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
        self.layout()?;
        let facts = Facts {
            visits: &self.at.visits,
            ..Facts::default()
        };
        self.runner
            .as_ref()
            .map(|r| self.scene.next(r.kernel(), &facts))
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
                let kernel = Kernel::new((me.measure)());
                let booted = Runner::boot_with_delivery_linked(
                    me.links,
                    me.plan.clone(),
                    Declared,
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
}
