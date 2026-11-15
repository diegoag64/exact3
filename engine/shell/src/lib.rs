//! The engine shell over the copied VM, instance tree and kernel.
#![forbid(unsafe_code)]
pub mod demand;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputStage {
    BeforeDispatch,
    Payload,
    Handler,
}
#[derive(Clone, Debug, Default)]
pub struct InputRecord {
    pub handler: Option<String>,
    pub refused_at: Option<InputStage>,
}
mod commit;
mod host;
mod views;
pub use exact_runner::RunnerLinks as Links;
pub use host::DEFAULT_VIEWPORT;
mod observation;
#[cfg(debug_assertions)]
mod provenance;
mod sources;
mod state;

use exact_engine_api::*;
use exact_kernel::{Kernel, PropId};
use exact_location::Reason;
use exact_plan::{EventKind, Plan, Stdlib, Value};
use exact_runner::{
    instance::Tree,
    runner::{router::routing, Routing},
    vm::{self, Env, Frame, Strings},
    Request,
};
use state::{State, Target};
use std::{collections::VecDeque, path::Path};

type Sources = dyn Fn(&str, &[Value]) -> Result<Request, String>;

#[derive(Clone, Debug)]
pub struct Capability(CapabilityInfo);

pub struct Shell {
    session: u64,
    clock: f64,
    sources: Box<Sources>,
    #[cfg(debug_assertions)]
    at: Option<provenance::At>,
    #[cfg(debug_assertions)]
    ids: exact_runner::instance::Ids,
    plan: Plan,
    strings: Strings,
    state: State,
    tree: Option<Tree>,
    kernel: Kernel,
    queue: VecDeque<Event>,
    turns: Vec<Turn>,
    inputs: Vec<Option<InputRecord>>,
    commands: Vec<(String, Vec<Value>)>,
    work: Vec<Work<Capability>>,
    cancelled: Vec<Ticket>,
    url: String,
    host: exact_engine_host::Host,
    platform: Option<std::rc::Rc<dyn Platform>>,
    viewport: Viewport,
    router_link: exact_runner::RouterLink,
    canonical: Option<exact_engine_host::Url>,
    visits: Vec<(u64, String)>,
    views: views::Views,
    #[cfg(test)]
    seed: Option<acceptance::Seed>,
}

impl Shell {
    fn at_missing(&self) -> bool {
        #[cfg(debug_assertions)]
        {
            self.at.is_none()
        }
        #[cfg(not(debug_assertions))]
        {
            true
        }
    }
    pub fn input_at(&self, index: u64) -> Option<&InputRecord> {
        self.inputs.get(index as usize)?.as_ref()
    }
    pub fn new(app: &Path, session: u64) -> Result<Self, String> {
        let (plan, _map) = contract::compile_path_mapped(app).map_err(|e| format!("{e:?}"))?;
        let missing = Box::new(|name: &str, _: &[Value]| Err(format!("bind source {name}")));
        #[allow(unused_mut)]
        let mut shell = Self::with_sources(plan, session, missing)?;
        #[cfg(debug_assertions)]
        {
            let table = _map.development_table(
                &shell.plan.encode(),
                app.parent().ok_or("name the app directory")?,
            )?;
            shell.development_sites(&table)?;
            shell.at.as_mut().unwrap().app = Some(app.into());
        }
        Ok(shell)
    }

    /// Bind inert request descriptions for sources supplied outside Contract.
    pub fn with_sources(plan: Plan, session: u64, sources: Box<Sources>) -> Result<Self, String> {
        Self::with_format(plan, session, sources, None)
    }

    /// Link formatting only for executors whose plans use the capability.
    pub fn with_format(
        plan: Plan,
        session: u64,
        sources: Box<Sources>,
        format: exact_runner::runner::FormatLink,
    ) -> Result<Self, String> {
        Self::planned(
            plan,
            session,
            sources,
            format,
            Some(routing),
            None,
            DEFAULT_VIEWPORT,
        )
    }
    #[allow(clippy::too_many_arguments)]
    fn planned(
        plan: Plan,
        session: u64,
        sources: Box<Sources>,
        format: exact_runner::FormatLink,
        router_link: exact_runner::RouterLink,
        platform: Option<std::rc::Rc<dyn Platform>>,
        viewport: Viewport,
    ) -> Result<Self, String> {
        if !exact_engine_host::valid(viewport) {
            return Err("supply a positive finite viewport and font".into());
        }
        let canonical = router_link
            .filter(|_| plan.router.is_some())
            .map(|_| exact_engine_host::canonical_url as exact_engine_host::Url);
        if let Some(entry) = canonical {
            entry(&plan, None).map_err(|e| e.to_string())?;
        }
        let strings = vm::intern(&plan);
        let state = State::initial(&plan, format)?;
        Ok(Self {
            session,
            clock: 0.0,
            sources,
            #[cfg(debug_assertions)]
            at: None,
            #[cfg(debug_assertions)]
            ids: Default::default(),
            plan,
            strings,
            state,
            tree: None,
            kernel: platform.as_ref().map_or_else(Kernel::with_monospace, |p| {
                Kernel::new(Box::new(exact_engine_host::Measure(p.clone())))
            }),
            queue: VecDeque::new(),
            turns: vec![],
            inputs: vec![],
            commands: vec![],
            work: vec![],
            cancelled: vec![],
            url: String::new(),
            host: exact_engine_host::Host::new(session)?,
            platform,
            viewport,
            router_link,
            canonical,
            visits: vec![],
            views: Default::default(),
            #[cfg(test)]
            seed: None,
        })
    }
    /// Drain queue heads as independent turns, after replies and continuations.
    pub fn land(&mut self) -> Verdict {
        let mut result = Verdict::Accepted;
        while let Some((m, _)) =
            exact_runner::runner::next_continuation(self.state.armed.keys().map(|m| (*m, 0.)), 0.)
        {
            let action = self.state.armed.remove(&m).unwrap();
            let verdict = self.turn(
                Cause::Edit(format!(
                    "then {}",
                    self.plan.str(self.plan.action(action).name)
                )),
                |me, state, router| me.action(state, router, action, &[], &[]),
            );
            if verdict != Verdict::Accepted {
                #[cfg(test)]
                if self.seed == Some(acceptance::Seed::ThenDrain) {
                    self.land();
                }
                return verdict;
            }
        }
        for m in 0..self.plan.mutations.len() {
            if self.state.in_flight(m) == 0 && !self.state.waiting[m].is_empty() {
                let verdict = self.turn(
                    Cause::Edit(format!(
                        "queue {}",
                        self.plan.str(self.plan.mutations[m].name)
                    )),
                    |me, state, _| {
                        let (source, args) = state.waiting[m].pop_front().unwrap();
                        state.pending_mutations[m] = true;
                        state.failed_mutations[m] = None;
                        me.request(
                            state,
                            Target::Mutation(m, source.clone(), state.next_ticket),
                            &source,
                            &args,
                            false,
                        )
                    },
                );
                if verdict != Verdict::Accepted {
                    result = verdict;
                }
            }
        }
        result
    }
    /// An idle clock advance changes no published value or view.
    pub fn advance_clock(&mut self, delta_ms: f64) -> Result<(), String> {
        let next = self.clock + delta_ms;
        if !delta_ms.is_finite() || delta_ms < 0.0 || !next.is_finite() {
            return Err("advance the clock by finite, nonnegative milliseconds".into());
        }
        self.clock = next;
        Ok(())
    }
    pub fn take_commands(&mut self) -> Vec<(String, Vec<Value>)> {
        std::mem::take(&mut self.commands)
    }
    pub fn observed_queues(&self) -> Vec<usize> {
        self.state.waiting.iter().map(|w| w.len()).collect()
    }
    fn router(&self) -> Result<Option<Box<dyn Routing>>, String> {
        self.router_link
            .map(|r| r(&self.plan))
            .transpose()
            .map(Option::flatten)
            .map_err(|e| format!("{e:?}"))
    }
    fn evaluate(
        &self,
        state: &State,
        router: Option<&dyn Routing>,
        code: exact_plan::Code,
        inputs: (&[Frame], &[Value]),
        allowed: &[u32],
    ) -> Result<vm::Outcome, String> {
        state.with_env(&self.plan, &self.strings, router, |env| {
            #[cfg(debug_assertions)]
            let eval = vm::eval_observed;
            #[cfg(not(debug_assertions))]
            let eval = vm::eval;
            eval(
                self.plan.code(code),
                &Env {
                    frames: inputs.0,
                    params: inputs.1,
                    ..env
                },
                allowed,
            )
            .map_err(|e| format!("{e:?}"))
        })
    }
    fn value(
        &self,
        state: &State,
        router: Option<&dyn Routing>,
        code: exact_plan::Code,
        frames: &[Frame],
        params: &[Value],
    ) -> Result<Value, String> {
        self.evaluate(state, router, code, (frames, params), &[])
            .map(|o| o.value)
    }
    fn event(
        &self,
        state: &mut State,
        router: Option<&dyn Routing>,
        event: &Event,
    ) -> Result<(), String> {
        state.input = Some(InputRecord {
            handler: None,
            refused_at: Some(InputStage::BeforeDispatch),
        });
        if let Event::Back = event {
            if let Some(r) = router {
                let slot = r.slot().0 as usize;
                state.slots[slot] = r
                    .call(&self.plan, Stdlib::Back, &[state.slots[slot].clone()])
                    .ok_or("Back requires a router value")?;
            }
            return Ok(());
        }
        let (node, mut kind, mut payload) = match event {
            Event::Press { node } => (*node, EventKind::Press, None),
            Event::Text { node, text } => (*node, EventKind::Input, Some(Value::str(text))),
            Event::Back => unreachable!(),
            Event::Shown { .. } | Event::Observed { .. } => {
                return Err("presented input is not supported by this executor".into())
            }
        };
        let tree = self.tree.as_ref().ok_or("open the app before input")?;
        let (site, frames) = tree
            .find(
                self.views.raw(node).ok_or("input targets a mounted node")?,
                |n| {
                    self.kernel
                        .node(self.views.view(n))
                        .and_then(|n| n.parent)
                        .and_then(|p| self.views.raw(p))
                },
                &mut 0,
            )
            .ok_or("input targets a mounted node")?;
        if matches!(event, Event::Text { .. })
            && !self
                .plan
                .node(site)
                .handlers
                .iter()
                .any(|h| self.plan.handler(h).event == EventKind::Input)
        {
            kind = EventKind::Change;
        }
        let handler = self
            .plan
            .node(site)
            .handlers
            .iter()
            .map(|h| self.plan.handler(h))
            .find(|h| h.event == kind)
            .ok_or("node has no handler for this input")?;
        state.input = Some(InputRecord {
            handler: Some(self.plan.str(self.plan.action(handler.action).name).into()),
            refused_at: Some(InputStage::Payload),
        });
        if let Event::Text { text, .. } = event {
            payload = Some(
                exact_runner::runner::control_payload(
                    &self.kernel,
                    node,
                    if kind == EventKind::Input {
                        "input"
                    } else {
                        "change"
                    },
                    &exact_runner::ControlValue::Text(text.clone()),
                )
                .map_err(|e| format!("{e:?}"))?,
            );
        }
        state.input.as_mut().unwrap().refused_at = Some(InputStage::Handler);
        let mut params = handler
            .args
            .iter()
            .map(|a| self.value(state, router, self.plan.arg(a).expr, &frames, &[]))
            .collect::<Result<Vec<_>, _>>()?;
        params.extend(payload);
        self.action(state, router, handler.action, &frames, &params)
    }
    fn action(
        &self,
        state: &mut State,
        router: Option<&dyn Routing>,
        id: exact_plan::ActionsId,
        frames: &[Frame],
        params: &[Value],
    ) -> Result<(), String> {
        #[cfg(test)]
        let check = self.seed != Some(acceptance::Seed::Boundary);
        #[cfg(not(test))]
        let check = true;
        if check {
            exact_runner::runner::check_action_arguments(&self.plan, id, params)
                .map_err(|e| format!("{e:?}"))?;
        }
        let action = self.plan.action(id);
        state.memo.params.replace(
            action
                .params
                .iter()
                .map(|p| self.plan.str(self.plan.param(p).name).into())
                .collect(),
        );
        let allowed: Vec<_> = action
            .writes
            .iter()
            .map(|w| self.plan.write(w).slot.0)
            .collect();
        let out = self.evaluate(state, router, action.body, (frames, params), &allowed)?;
        if !out.row_writes.is_empty() {
            return Err("use root state and declared sources with this engine".into());
        }
        for (name, args) in out.commands {
            match name.as_str() {
                "setMode" => {
                    if let [a, v] = args.as_slice() {
                        if let Some(pin) = a.as_str().zip(v.as_str()) {
                            if let Some(mode) =
                                exact_runner::runner::window_with(&self.plan, state.mode, &[pin])
                            {
                                state.mode = mode;
                            }
                        }
                    }
                }
                "setLocale" | "setRootFontSize" => {
                    return Err(format!("bind the runtime command {name}"))
                }
                "scrollIntoView" if args.len() == 7 => {
                    return Err("list-row scrolling requires a windowed list".into())
                }
                _ => state.commands.push((name, args)),
            }
        }
        #[cfg(debug_assertions)]
        state.assignments.extend(
            out.write_sites
                .iter()
                .map(|(pc, slot, _)| (*slot, (u64::from(id.0) << 32) | u64::from(*pc))),
        );
        let assigned: Vec<_> = self
            .plan
            .mutations
            .iter()
            .enumerate()
            .filter_map(|(m, row)| {
                exact_runner::runner::assign_mutation(
                    row.mode,
                    out.writes.iter().any(|(s, _)| *s == row.slot.0),
                    &mut state.failed_mutations[m],
                )
                .then_some(m)
            })
            .collect();
        for (slot, value) in out.writes {
            state.slots[slot as usize] = value;
        }
        for r in out.refreshes {
            state.resources[r as usize].force = true;
        }
        // Sends are staged on candidate state; the turn releases them after publication.
        for (m, source, args) in out.sends {
            self.stage_send(state, m as usize, &source, &args)?;
        }
        for m in assigned {
            Self::forget_mutation(state, m);
        }
        Ok(())
    }
    fn turn(
        &mut self,
        cause: Cause,
        prepare: impl FnOnce(&Self, &mut State, Option<&dyn Routing>) -> Result<(), String>,
    ) -> Verdict {
        let mut candidate = self.state.clone();
        candidate.memo.begin();
        candidate.memo.before_clock = Some(candidate.now_ms);
        candidate.now_ms = self.clock;
        #[cfg(test)]
        if self.seed == Some(acceptance::Seed::Clock) {
            candidate.now_ms = 0.0;
        }
        candidate.input = None;
        candidate.staged.clear();
        candidate.commands.clear();
        #[cfg(debug_assertions)]
        candidate.assignments.clear();
        let mut released = vec![];
        let mut cancelled = vec![];
        let result: Result<(), String> = (|| {
            let router = self.router()?;
            prepare(self, &mut candidate, router.as_deref())?;
            candidate.memo.before_clock = None;
            self.settle(&mut candidate, router.as_deref())?;
            #[cfg(test)]
            acceptance::prepare_seed(self, &mut candidate, router.as_deref())?;
            if candidate
                .slots
                .iter()
                .zip(&self.plan.slots)
                .any(|(v, s)| !v.conforms(&self.plan, s.ty))
            {
                return Err("a state value does not conform to its declared type".into());
            }
            let mut views = self.views.clone();
            let (tree, kernel, _ids, ops) = state::prepare_tree(
                &candidate,
                &self.plan,
                &self.strings,
                router.as_deref(),
                &mut views,
                self.platform.clone(),
                self.viewport,
            )?;
            let url = if let Some(r) = router.as_deref() {
                let value = &candidate.slots[r.slot().0 as usize];
                let change = r.change(value).map_err(|e| format!("{e:?}"))?;
                self.visits = change.map_or_else(Vec::new, |c| c.visits);
                r.read(value)
                    .and_then(|v| exact_route::top(&v).map(|e| e.location()))
                    .ok_or("the router value is invalid")?
            } else {
                "/".into()
            };
            let url = self
                .canonical
                .map_or_else(|| Ok(url.clone()), |entry| entry(&self.plan, Some(&url)))
                .map_err(|e| e.to_string())?;
            self.commit_kernel(&kernel, ops)?;
            self.release(&candidate, &mut released, &mut cancelled);
            #[cfg(debug_assertions)]
            {
                self.ids = _ids;
            }
            self.tree = Some(tree);
            self.url = url;
            self.views = views;
            self.host.retain(&self.kernel);
            Ok(())
        })();
        let verdict = if result.is_ok() {
            Verdict::Accepted
        } else {
            Verdict::CommitRefused
        };
        let writes = if verdict == Verdict::Accepted {
            candidate
                .slots
                .iter()
                .zip(&self.state.slots)
                .zip(&self.plan.slots)
                .enumerate()
                .filter(|(_, ((a, b), _))| a != b)
                .map(|(_slot, ((v, _), s))| {
                    #[cfg(debug_assertions)]
                    let source = self.at.as_mut().and_then(|at| {
                        candidate
                            .assignments
                            .get(&(_slot as u32))
                            .and_then(|pc| at.locate(*pc, true))
                    });
                    #[cfg(not(debug_assertions))]
                    let source = None;
                    Write {
                        slot: self.plan.str(s.name).into(),
                        value: json(v),
                        source,
                    }
                })
                .collect()
        } else {
            vec![]
        };
        #[allow(unused_mut)]
        let mut candidate_reads = candidate.memo.named_reads();
        #[cfg(test)]
        acceptance::finish_seed(self, &candidate, verdict, &mut candidate_reads);
        let mut input = candidate.input.clone();
        if verdict == Verdict::Accepted {
            if let Some(r) = &mut input {
                r.refused_at = None;
            }
            #[cfg(test)]
            if self.seed == Some(acceptance::Seed::Commands) {
                candidate.commands.clear();
            }
            self.commands.extend(candidate.commands.clone());
            self.state = candidate;
        }
        self.inputs.push(input);
        self.turns.push(Turn {
            index: self.turns.len() as u64,
            cause,
            reads: candidate_reads,
            writes,
            verdict,
            released,
            cancelled,
            url: self.url.clone(),
        });
        if let Err(error) = result {
            eprintln!("commit refused: {error}; repair the input and retry");
        }
        verdict
    }
}

fn json(value: &Value) -> String {
    let mut out = String::new();
    exact_runner::agent::untyped_json(value, &mut out);
    out
}

impl Engine for Shell {
    type Capability = Capability;
    fn info(c: &Capability) -> CapabilityInfo {
        c.0.clone()
    }
    fn post(&mut self, event: Event) -> Verdict {
        if self.queue.len() >= 16 {
            return Verdict::QueueFull;
        }
        self.queue.push_back(event);
        Verdict::Queued
    }
    fn run(&mut self) -> Verdict {
        let Some(event) = self.queue.pop_front() else {
            return Verdict::Idle;
        };
        self.input(event)
    }
    fn sync(&mut self, question: Question) -> Result<Answered, Verdict> {
        while self.run() != Verdict::Idle {}
        Ok(match question {
            Question::Find { test_id } => Answered::Node(
                self.kernel
                    .find_first_by_test_id(&test_id)
                    .and_then(|k| self.kernel.node_by_key(k))
                    .map(|n| n.id),
            ),
            Question::Text { node } => {
                let (mut stack, mut texts) = (vec![node], vec![]);
                while let Some(id) = stack.pop() {
                    if let Some(n) = self.kernel.node(id) {
                        for prop in [PropId::Text, PropId::Value] {
                            if let Some(text) = n.props.str(prop) {
                                texts.push(text.into());
                            }
                        }
                        stack.extend(n.children().into_iter().rev());
                    }
                }
                Answered::Texts(texts)
            }
            Question::Sources if self.at_missing() => Answered::Texts(vec![]),
            #[cfg(debug_assertions)]
            q => self.inspect(q)?,
            #[cfg(not(debug_assertions))]
            _ => return Err(Verdict::AppRefused),
        })
    }
    fn deliver(&mut self, c: &Capability, reply: Reply) -> Verdict {
        let verdict = if c.0.session != self.session {
            Verdict::WrongSession
        } else {
            self.state
                .issued
                .get(&c.0.ticket)
                .map_or(Verdict::UnknownCapability, |(_, v)| *v)
        };
        if verdict != Verdict::Queued {
            self.inputs.push(None);
            self.turns.push(Turn {
                index: self.turns.len() as u64,
                cause: Cause::Deliver(c.0.ticket),
                reads: vec![],
                writes: vec![],
                verdict,
                released: vec![],
                cancelled: vec![],
                url: self.url.clone(),
            });
            return verdict;
        }
        let target = self.state.issued[&c.0.ticket].0.clone();
        let mut succeeded = false;
        let verdict = self.turn(Cause::Deliver(c.0.ticket), |me, state, _| {
            state.issued.get_mut(&c.0.ticket).unwrap().1 = Verdict::Consumed;
            succeeded = me.answer(state, &target, reply)?;
            #[cfg(test)]
            if me.seed == Some(acceptance::Seed::ReplyOutcome) {
                if let Target::Mutation(m, _, _) = target {
                    succeeded = state.failed_mutations[m].is_none();
                }
            }
            Ok(())
        });
        if let Target::Mutation(m, _, _) = target {
            if let Some(action) = exact_runner::runner::mutation_then(
                verdict == Verdict::Accepted,
                succeeded,
                self.plan.mutations[m].then,
            ) {
                self.state.armed.insert(m, action);
            }
        }
        #[cfg(test)]
        if self.seed == Some(acceptance::Seed::EarlyThen) {
            self.land();
        }
        verdict
    }
    fn take_work(&mut self) -> Vec<Work<Capability>> {
        std::mem::take(&mut self.work)
    }
    fn take_cancelled(&mut self) -> Vec<Ticket> {
        #[cfg(test)]
        if self.seed == Some(acceptance::Seed::Cancellation) {
            self.cancelled.clear();
        }
        std::mem::take(&mut self.cancelled)
    }
    fn resize(&mut self, viewport: Viewport) -> Verdict {
        self.resized(viewport)
    }
    fn acknowledge(&mut self, shown: Acknowledgement) -> Verdict {
        self.host.acknowledge(shown)
    }
    fn refuse(&mut self, shown: Acknowledgement) -> Verdict {
        self.host.refuse(shown)
    }
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        self.revision()
    }
    fn open(&mut self, url: &str) -> Result<String, Refusal> {
        let refusal = |detail| Refusal {
            reason: Reason::UnknownRoute,
            detail,
            fix: "Open a URL declared by the app and repair any refused state.",
        };
        if self.plan.router.is_none() && url == "/" && self.tree.is_some() {
            return Ok(self.url.clone());
        }
        let canonical = match self.canonical {
            Some(entry) => entry(&self.plan, Some(url))?,
            None if url == "/" => url.into(),
            None => return Err(refusal(format!("no route matches {url}"))),
        };
        let url = canonical.as_str();
        let boot = self.tree.is_none();
        let verdict = self.turn(Cause::Open(url.into()), |me, state, router| {
            if let Some(r) = router {
                let i = r.slot().0 as usize;
                state.slots[i] = if boot {
                    r.initial(None, url).map_err(|e| format!("{e:?}"))?
                } else {
                    r.call(
                        &me.plan,
                        Stdlib::Go,
                        &[state.slots[i].clone(), Value::str(url)],
                    )
                    .ok_or("the URL cannot be opened")?
                };
            }
            Ok(())
        });
        if verdict == Verdict::Accepted {
            Ok(self.url.clone())
        } else {
            Err(refusal(format!("{verdict:?}")))
        }
    }
    fn url(&self) -> String {
        self.url.clone()
    }
    fn turns(&self, from: u64) -> Vec<Turn> {
        self.turns.iter().skip(from as usize).cloned().collect()
    }
}

#[cfg(test)]
#[path = "../tests/acceptance/mod.rs"]
mod acceptance;
