//! The interim engine: [`Engine`] over the copied runner, so the pieces beside it start
//! before the shell exists. The shell retires it (README).
#![forbid(unsafe_code)]

#[cfg(test)]
mod token_tests;

use contract_syntax::Span;
use exact_engine_api::*;
use exact_kernel::{Kernel, Offer};
use exact_location::Reason;
use exact_plan::{Plan, Value};
use exact_runner::runner::{router::launch_matches, ControlValue, Event as Raw, RunnerError};
use exact_runner::{agent, DataError, DataSource, FailureKind, Outcome, Response, Runner};
use exact_scene::{Acknowledgement, Facts, Producer, Tables};
use serde_json::Value as Json;
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};

/// Every source this engine asks is declared in Contract; none is a data module.
pub struct Declared;
impl DataSource for Declared {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }
}

/// Minted only here, for work the runner handed out.
#[derive(Clone, Debug)]
pub struct Capability(CapabilityInfo);

const QUEUE_BOUND: usize = 16;

pub struct Interim {
    app: PathBuf,
    session: u64,
    plan: Plan,
    map: contract::SourceMap,
    runner: Option<Runner<Declared>>,
    at: Ledger,
    scene: Producer,
}

/// What the interim keeps beside the runner.
#[derive(Default)]
struct Ledger {
    files: Vec<PathBuf>,
    queue: VecDeque<Event>,
    /// Each issued ticket: `Queued` while pending, then `Consumed` or `Cancelled`.
    issued: BTreeMap<Ticket, Verdict>,
    work: Vec<Work<Capability>>,
    cancelled: Vec<Ticket>,
    turns: Vec<Turn>,
    url: String,
    top: u64,
    /// The router's retained visits, each with its canonical URL.
    visits: Vec<(u64, String)>,
    /// The kernel epoch at the last take; it moves only on a commit that changed something.
    shown: u64,
}

impl Interim {
    /// Compile `app.contract` (with its design) for session `session`; nothing runs
    /// until the first [`Engine::open`].
    pub fn new(app: &Path, session: u64) -> Result<Self, String> {
        let (plan, map) = contract::compile_path_mapped(app).map_err(|e| e.to_string())?;
        let dir = app.parent().ok_or("name the app's app.contract")?;
        let (app, runner, at) = (dir.to_path_buf(), None, Ledger::default());
        let scene = Producer::new(session, 1)?;
        Ok(Self {
            app,
            session,
            plan,
            map,
            runner,
            at,
            scene,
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

    /// The posted input not yet run, oldest first.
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

    /// Run `act` as one turn and record it: writes, released work, cancellations, URL.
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
                    .and_then(|(pc, _, _)| self.map.write(*pc))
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

    /// The text under `node` in tree order: text nodes' text and fields' values.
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

    /// The node's whole declaration and the tokens its style read.
    fn site(&mut self, node: Node) -> Option<Site> {
        let runner = self.runner.as_ref()?;
        let (file, span) = self.map.node_extent(runner.site_of(node)?.0 .0 as usize)?;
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

/// A commit that changed nothing (a Back with nowhere to go) is still accepted;
/// `Idle` answers only an empty queue.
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
                let edit = contract::forma_params::edit_design_token(
                    &self.app.join("app.contract"),
                    &name,
                    &value,
                    |plan, map| {
                        self.runner
                            .as_mut()
                            .ok_or("open the app before editing")?
                            .replace_design_plan(plan.clone())
                            .map_err(|e| format!("{e:?}"))?;
                        (self.plan, self.map) = (plan, map);
                        Ok(())
                    },
                )
                .map_err(|_| Verdict::AppRefused)?;
                Answered::Texts(edit.changed_lines())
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

    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        let runner = self.runner.as_mut();
        let Some(runner) = runner.filter(|r| r.kernel().epoch() != self.at.shown) else {
            return Ok(None);
        };
        // Laid out at a phone's viewport, as a host lays out before it applies.
        for root in runner.roots() {
            let offer = Offer::definite(390., 844.);
            (runner.kernel_mut().compute_layout(root, offer)).map_err(|e| e.to_string())?;
        }
        // A take reports what was published once, refused or not, and acknowledges it.
        self.at.shown = runner.kernel().epoch();
        let facts = Facts {
            visits: &self.at.visits,
            ..Facts::default()
        };
        let revision = self.scene.publish(runner.kernel(), &facts)?;
        let taken = revision.as_ref().map(|r| r.header.revision);
        taken.map_or(Ok(()), |r| {
            self.scene
                .acknowledge(&Acknowledgement::new(self.session, r, 1))
        })?;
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
                let kernel = Kernel::with_monospace();
                let booted =
                    Runner::boot(me.plan.clone(), Declared, kernel, Default::default(), url);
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
