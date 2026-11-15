//! Interim [`Engine`] over the copied runner, retired by the shell (README).
#![forbid(unsafe_code)]
mod build;
#[cfg(test)]
mod token_tests;
pub use build::DEFAULT_VIEWPORT;
mod host;
mod links;
mod observed;
use contract_syntax::Span;
use exact_engine_api::*;
use exact_kernel::Kernel;
use exact_location::Reason;
use exact_plan::{Plan, Value};
use exact_runner::runner::{ControlValue, Event as Raw, RunnerError};
pub use exact_runner::RunnerLinks as Links;
use exact_runner::{
    agent, DataError, DataSource, FailureKind as RunnerFailure, Outcome, Response, Runner,
};
use exact_scene::{Facts, Producer, Snapshot, Tables, Target};
use serde_json::Value as Json;
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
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
    map: Option<Box<build::Sites>>,
    edit: Option<Edit>,
    host: Option<std::rc::Rc<dyn Platform>>,
    viewport: Viewport,
    snapshot: Snapshot,
    flight: bool,
    runner: Option<Runner<Declared>>,
    at: Ledger,
    scene: Producer,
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
    laid_out: Option<u64>,
    composing: BTreeMap<Node, (u32, u32, String)>,
}
impl Interim {
    /// Construct from a delivered plan, without compiling or loading source files.
    pub fn from_plan(
        plan: &[u8],
        session: u64,
        host: Box<dyn Platform>,
        viewport: Viewport,
        links: Links,
    ) -> Result<Self, String> {
        let plan = Plan::decode(plan).map_err(|e| e.to_string())?;
        links::check(&plan, links)?;
        Self::planned(plan, session, Some(host), viewport, links)
    }
    fn planned(
        plan: Plan,
        session: u64,
        host: Option<Box<dyn Platform>>,
        viewport: Viewport,
        links: Links,
    ) -> Result<Self, String> {
        if !host::valid(viewport) {
            return Err("supply a positive finite viewport and font".into());
        }
        Ok(Self {
            app: PathBuf::new(),
            session,
            plan,
            links,
            map: None,
            edit: None,
            host: host.map(Into::into),
            viewport,
            runner: None,
            at: Ledger::default(),
            scene: Producer::new(session, 1)?,
            snapshot: Snapshot::default(),
            flight: false,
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
        let mut tables = exact_scene::walk(runner.kernel(), &facts)?;
        for (&node, (generation, _, text)) in &self.at.composing {
            let current = runner.kernel().node(node).map(|n| n.key.generation);
            if current == Some(*generation) {
                if let Some((_, value)) = tables.sides.texts.get_mut(&u64::from(node)) {
                    value.clone_from(text);
                }
            }
        }
        Ok(Some(tables))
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
        let verdict = act(self);
        if let Some(runner) = &self.runner {
            let kernel = runner.kernel();
            self.at
                .composing
                .retain(|&node, (g, ..)| kernel.node(node).is_some_and(|n| n.key.generation == *g));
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
            .collect();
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
                (at.url, at.top) = (change.location(), change.top);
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
    fn current(&self) -> Result<Snapshot, String> {
        let mut current = Snapshot::default();
        if let Some(tables) = self.walk()? {
            let r = Producer::new(self.session, 1)?
                .next(tables)?
                .expect("fresh scene");
            current.apply(&r)?;
        }
        Ok(current)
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
fn source(files: &mut Vec<PathBuf>, file: &Path, (span, end): (Span, Span)) -> Option<Source> {
    let text = std::fs::read_to_string(file).ok()?;
    let offset = |l, c| {
        let lines = text.split_inclusive('\n').take(l as usize - 1);
        lines.map(str::len).sum::<usize>() as u32 + c - 1
    };
    let index = files.iter().position(|f| f == file).unwrap_or(files.len());
    if index == files.len() {
        files.push(file.to_path_buf());
    }
    Some(Source {
        file: index as u32,
        start: offset(span.line, span.col),
        end: offset(end.line, end.end_col),
    })
}
fn json(value: &Value) -> String {
    let mut out = String::new();
    agent::untyped_json(value, &mut out);
    out
}
fn committed<T>(result: Result<T, RunnerError>) -> Verdict {
    result.map_or(Verdict::CommitRefused, |_| Verdict::Accepted)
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
            let event = if let Event::Shown {
                revision,
                generation,
                input,
            } = event
            {
                let node = match *input {
                    Event::Press { node } | Event::Text { node, .. } => node,
                    _ => return Verdict::Dropped,
                };
                let target = Target::new(revision, node, generation);
                let current = Target::new(0, node, generation);
                if me.snapshot.resolve(&target).is_err()
                    || me.current().and_then(|s| s.resolve(&current)).is_err()
                {
                    return Verdict::Dropped;
                }
                *input
            } else {
                event
            };
            if let Event::Observed { record, value } = event {
                return me.observed(record, &value);
            }
            let Some(runner) = me.runner.as_mut() else {
                return Verdict::Ended;
            };
            match event {
                Event::Press { node } => committed(runner.dispatch(node, Raw::Press)),
                Event::Text { node, text } => {
                    let raw = Raw::Input(ControlValue::Text(text));
                    committed(runner.dispatch(node, raw))
                }
                Event::Back => committed(runner.host_back(me.at.top)),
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
            match runner.fulfill(ticket, outcome) {
                Ok(_) if runner.land_then().error.is_some() => Verdict::CommitRefused,
                Ok(None) => Verdict::Cancelled,
                result => committed(result),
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
        if self.viewport != viewport {
            self.at.laid_out = None;
        }
        self.viewport = viewport;
        self.layout()
            .map_or(Verdict::AppRefused, |_| Verdict::Accepted)
    }
    fn acknowledge(&mut self, shown: Acknowledgement) -> Verdict {
        if shown.session != self.session {
            return Verdict::WrongSession;
        }
        if shown.generation != 1 {
            return Verdict::StaleGeneration;
        }
        if self.scene.acknowledge(&shown).is_err() {
            return Verdict::OutOfOrder;
        }
        self.flight = shown.revision != self.snapshot.header.revision;
        Verdict::Accepted
    }
    fn refuse(&mut self, shown: Acknowledgement) -> Verdict {
        if shown.session != self.session {
            return Verdict::WrongSession;
        }
        if shown.generation != 1 {
            return Verdict::StaleGeneration;
        }
        if !self.flight || shown.revision != self.snapshot.header.revision {
            return Verdict::OutOfOrder;
        }
        self.scene.refused();
        self.flight = false;
        Verdict::Accepted
    }
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        if self.flight {
            return Ok(None);
        }
        self.layout()?;
        let revision = self
            .walk()?
            .map(|t| self.scene.next(t))
            .transpose()?
            .flatten();
        if let Some(r) = &revision {
            self.snapshot.apply(r)?;
            self.flight = true;
        }
        Ok(revision)
    }
    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        if self.plan.router.is_none() && url == "/" && self.runner.is_some() {
            return Ok(self.at.url.clone());
        }
        let matches = match &self.runner {
            Some(runner) => runner.route_matches(url),
            None if self.plan.router.is_none() => url == "/",
            None => self.links.router.expect("checked router link")(&self.plan)
                .map_err(|e| Refusal {
                    reason: Reason::Table,
                    detail: format!("{e:?}"),
                    fix: "Supply a valid routes table.",
                })?
                .is_some_and(|r| r.matches_pattern(url)),
        };
        if !matches {
            let (reason, detail) = (Reason::UnknownRoute, format!("no route matches {url}"));
            return Err(Refusal {
                reason,
                detail,
                fix: "Open a URL the routes table declares.",
            });
        }
        let verdict = self.turn(Cause::Open(url.into()), |me| match me.runner.as_mut() {
            Some(runner) => committed(runner.host_go(url)),
            None => {
                let measurer: Box<dyn exact_kernel::TextMeasurer> = match &me.host {
                    Some(host) => Box::new(host::Measure(host.clone())),
                    None => Box::new(exact_kernel::MonospaceMeasurer::default()),
                };
                let kernel = Kernel::new(measurer);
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
