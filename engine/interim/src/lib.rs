//! The interim engine: [`Engine`] over the copied runner, so the pieces beside it start
//! before the shell exists. The shell retires it (README).
#![forbid(unsafe_code)]
mod build;
#[cfg(test)]
mod token_tests;
pub use build::DEFAULT_VIEWPORT;
mod host;
use contract_syntax::Span;
use exact_engine_api::*;
use exact_kernel::Kernel;
use exact_location::Reason;
use exact_plan::{Plan, Value};
use exact_runner::runner::{router::launch_matches, ControlValue, Event as Raw, RunnerError};
use exact_runner::{agent, DataError, DataSource, FailureKind, Outcome, Response, Runner};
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
    map: Option<contract::SourceMap>,
    edit: Option<Edit>,
    host: std::rc::Rc<dyn Platform>,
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
}
impl Interim {
    /// Construct from a delivered plan, without compiling or loading source files.
    pub fn from_plan(
        plan: &[u8],
        session: u64,
        host: Box<dyn Platform>,
        viewport: Viewport,
    ) -> Result<Self, String> {
        let plan = Plan::decode(plan).map_err(|e| e.to_string())?;
        Self::planned(plan, session, host, viewport)
    }
    fn planned(
        plan: Plan,
        session: u64,
        host: Box<dyn Platform>,
        viewport: Viewport,
    ) -> Result<Self, String> {
        if !host::valid(viewport) {
            return Err("supply a positive finite viewport and font".into());
        }
        Ok(Self {
            app: PathBuf::new(),
            session,
            plan,
            map: None,
            edit: None,
            host: host.into(),
            viewport,
            runner: None,
            at: Ledger::default(),
            scene: Producer::new(session, 1)?,
            snapshot: Snapshot::default(),
            flight: false,
        })
    }
    /// The fresh walk of what the last take published, for the scene's acceptance check.
    pub fn walk(&self) -> Result<Option<Tables>, String> {
        let facts = Facts {
            visits: &self.at.visits,
            ..Facts::default()
        };
        (self.runner.as_ref())
            .map(|r| exact_scene::walk(r.kernel(), &facts))
            .transpose()
    }
    pub fn posted(&mut self) -> &mut VecDeque<Event> {
        &mut self.at.queue
    }
    fn slots(&self) -> Vec<(String, String)> {
        let Some(runner) = &self.runner else {
            return vec![];
        };
        let names = self.plan.slots.iter().map(|s| self.plan.str(s.name));
        let value = |n: &str| runner.slot(n).map(|v| (n.to_string(), json(v)));
        names.filter_map(value).collect()
    }
    fn turn(&mut self, cause: Cause, act: impl FnOnce(&mut Self) -> Verdict) -> Verdict {
        let before = self.slots();
        let verdict = act(self);
        let (index, at) = (self.at.turns.len() as u64, &mut self.at);
        let (mut released, mut cancelled) = (vec![], vec![]);
        if let Some(runner) = self.runner.as_mut() {
            if let Some(change) = runner.take_router_change() {
                (at.url, at.top) = (change.location(), change.top);
                at.visits = change.visits;
            }
            for out in runner.take_requests() {
                let (ticket, session) = (out.ticket, self.session);
                let kind = exact_model::Kind::OneShot;
                let info = CapabilityInfo {
                    ticket,
                    session,
                    generation: 1,
                    owner: 0,
                    kind,
                };
                at.issued.insert(ticket, Verdict::Queued);
                released.push(ticket);
                let (target, forced, r) = (out.target, out.forced, out.request);
                let (method, url, headers, body) = (r.method, r.url, r.headers, r.body);
                let capability = Capability(info);
                at.work.push(Work {
                    capability,
                    target,
                    method,
                    url,
                    headers,
                    body,
                    forced,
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
        let url = at.url.clone();
        let assignments = self
            .runner
            .as_mut()
            .map(|r| r.take_assignment_writes())
            .unwrap_or_default();
        let after: Vec<_> = self
            .slots()
            .into_iter()
            .filter(|w| !before.contains(w))
            .collect();
        let writes = after
            .into_iter()
            .map(|(slot, value)| Write {
                source: assignments
                    .iter()
                    .rev()
                    .find(|(_, s, v)| {
                        self.plan.str(self.plan.slots[*s as usize].name) == slot && json(v) == value
                    })
                    .and_then(|(pc, _, _)| self.map.as_ref()?.write(*pc))
                    .and_then(|(file, span)| source(&mut self.at.files, file, span)),
                slot,
                value,
            })
            .collect();
        let turn = Turn {
            index,
            cause,
            // The copied runner evaluates eagerly and keeps no account of what it read.
            reads: Vec::new(),
            writes,
            verdict,
            released,
            cancelled,
            url,
        };
        self.at.turns.push(turn);
        verdict
    }
    fn texts(&self, node: u64) -> Result<Vec<String>, Verdict> {
        let runner = self.runner.as_ref().ok_or(Verdict::Ended)?;
        let tree: Json = serde_json::from_str(&agent::tree(runner)).or(Err(Verdict::AppRefused))?;
        let nodes = tree["nodes"].as_array().ok_or(Verdict::AppRefused)?;
        let (mut stack, mut out) = (vec![node], vec![]);
        while let Some(id) = stack.pop() {
            let Some(n) = nodes.iter().find(|n| n["id"] == id) else {
                continue;
            };
            let props = ["text", "value"].map(|k| n["props"][k].as_str());
            out.extend(props.into_iter().flatten().map(String::from));
            let children = n["children"].as_array().into_iter().flatten();
            stack.extend(children.rev().filter_map(Json::as_u64));
        }
        Ok(out)
    }
    fn site(&mut self, node: Node) -> Option<Site> {
        let runner = self.runner.as_ref()?;
        let (file, span) = self
            .map
            .as_ref()?
            .node_extent(runner.site_of(node)?.0 .0 as usize)?;
        let style: Json = serde_json::from_str(&agent::node(runner, node)).ok()?;
        let style = style["style"].as_object().into_iter().flatten();
        let token =
            |(k, v): (&String, &Json)| Some((k.clone(), v["token"]["text"].as_str()?.into()));
        let tokens = style.filter_map(token).collect();
        let source = source(&mut self.at.files, file, span)?;
        Some(Site { source, tokens })
    }
}
fn source(files: &mut Vec<PathBuf>, file: &Path, (span, end): (Span, Span)) -> Option<Source> {
    let text = std::fs::read_to_string(file).ok()?;
    let offset = |l, c| {
        text.split_inclusive('\n')
            .take(l as usize - 1)
            .map(str::len)
            .sum::<usize>() as u32
            + c
            - 1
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
                let target = Target {
                    revision,
                    node,
                    generation,
                };
                if me.snapshot.resolve(&target).is_err() {
                    return Verdict::Dropped;
                }
                *input
            } else {
                event
            };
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
                Event::Shown { .. } => unreachable!(),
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
            Question::Text { node } => Answered::Texts(self.texts(node as u64)?),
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
                Reply::Failed { message } => Outcome::Failed {
                    kind: FailureKind::Network,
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
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        if self.flight {
            return Ok(None);
        }
        self.layout()?;
        let Some(runner) = self.runner.as_ref() else {
            return Ok(None);
        };
        let facts = Facts {
            visits: &self.at.visits,
            ..Facts::default()
        };
        let revision = self.scene.publish(runner.kernel(), &facts)?;
        if let Some(r) = &revision {
            self.snapshot.apply(r)?;
            self.flight = true;
        }
        Ok(revision)
    }
    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        let matches = match &self.runner {
            Some(runner) => runner.route_matches(url),
            None => launch_matches(&self.plan, url).unwrap_or(false),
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
                let kernel = Kernel::new(Box::new(host::Measure(me.host.clone())));
                let booted = Runner::boot(
                    me.plan.clone(),
                    Declared,
                    kernel,
                    exact_runner::Viewport::sized(
                        me.viewport.width as f64,
                        me.viewport.height as f64,
                    ),
                    url,
                );
                me.runner = booted.map(Runner::observing_assignments).ok();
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
