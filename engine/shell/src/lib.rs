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
pub use exact_runner::RunnerLinks as Links;
pub use host::DEFAULT_VIEWPORT;
mod members;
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
    failure::Failure,
    instance::Tree,
    runner::{router::routing, Routing},
    vm::{self, Env, Frame, Strings},
    Request,
};
use state::{State, Target};
use std::{collections::VecDeque, path::Path};

type Sources = dyn Fn(&str, &[Value]) -> Result<Request, String>;

#[derive(Clone, Debug)]
pub struct Capability(CapabilityInfo, reply_authority::ReplyStamp);

pub struct Shell {
    session: u64,
    clock: f64,
    scheduled: Option<f64>,
    sources: Box<Sources>,
    #[cfg(debug_assertions)]
    at: Option<provenance::At>,
    ids: exact_runner::instance::Ids,
    plan: Plan,
    strings: Strings,
    state: State,
    refused_projection: Option<Box<State>>,
    last_refusal: Option<String>,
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
    viewport: Viewport,
    router_link: exact_runner::RouterLink,
    canonical: Option<exact_engine_host::Url>,
    visits: Vec<(u64, String)>,
    routes: Vec<(u64, u32)>,
    #[cfg(test)]
    seed: Option<acceptance::Seed>,
    #[cfg(test)]
    observed_reads: std::cell::RefCell<acceptance::record::Observations>,
    #[cfg(test)]
    reply_clone_counts: std::cell::Cell<[usize; 2]>,
    #[cfg(test)]
    seed_owner_copy: bool,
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
            scheduled: None,
            sources,
            #[cfg(debug_assertions)]
            at: None,
            ids: Default::default(),
            plan,
            strings,
            state,
            refused_projection: None,
            last_refusal: None,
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
            viewport,
            router_link,
            canonical,
            visits: vec![],
            routes: vec![],
            #[cfg(test)]
            seed: None,
            #[cfg(test)]
            observed_reads: Default::default(),
            #[cfg(test)]
            reply_clone_counts: Default::default(),
            #[cfg(test)]
            seed_owner_copy: false,
        })
    }
    /// Drain continuations and waiting heads in scheduling order, one turn at a time.
    pub fn land(&mut self) -> Verdict {
        self.last_refusal = None;
        loop {
            let continuation = exact_runner::runner::next_continuation(
                self.state.armed.iter().map(|(m, (_, at))| (*m, *at)),
                self.clock,
            );
            #[allow(unused_mut)]
            let mut head = exact_runner::runner::next_continuation(
                self.state.next_due.iter().copied().enumerate(),
                self.clock,
            );
            #[cfg(test)]
            if self.seed == Some(acceptance::Seed::DrainThen) && continuation.is_some() {
                head = None;
            }
            if let Some((m, at)) = head.filter(|(_, at)| {
                exact_runner::runner::head_precedes(*at, continuation.map(|(_, at)| at))
            }) {
                self.state.next_due[m] = f64::INFINITY;
                self.scheduled = Some(at);
                let mut ask_failed = false;
                let verdict = self.turn(
                    Cause::Edit(format!(
                        "queue {}",
                        self.plan.str(self.plan.mutations[m].name)
                    )),
                    |me, state, _, _| {
                        #[allow(unused_mut)]
                        let (source, mut args) = state.waiting[m].pop_front().unwrap();
                        #[cfg(test)]
                        if me.seed == Some(acceptance::Seed::LateQueueArgument)
                            && args == [Value::Number(20.)]
                        {
                            if let Some(i) = me
                                .plan
                                .slots
                                .iter()
                                .position(|s| me.plan.str(s.name) == "n")
                            {
                                args[0] = state.slots[i].clone();
                            }
                        }
                        state.pending_mutations[m] = true;
                        state.failed_mutations[m] = None;
                        me.request(
                            state,
                            Target::Mutation(m, source.clone(), state.next_ticket),
                            &source,
                            &args,
                            false,
                        )
                        .inspect_err(|_| ask_failed = true)
                    },
                );
                self.state.next_due[m] = f64::INFINITY;
                let mut result = verdict;
                if verdict != Verdict::Accepted {
                    if exact_runner::runner::queue_stalls(ask_failed) {
                        self.state.stalled.insert(m, self.queue_basis());
                        #[cfg(test)]
                        if self.seed == Some(acceptance::Seed::QueueStop) {
                            self.scheduled = None;
                            continue;
                        }
                    } else {
                        let published = self
                            .refused_projection
                            .as_deref()
                            .unwrap_or(&self.state)
                            .clone();
                        let was = self.state.pending_mutations[m];
                        self.state.waiting[m].pop_front().unwrap();
                        let mut state = std::mem::take(&mut self.state);
                        let shown = self.end_refresh_write(&mut state, m, false);
                        state.pending_mutations[m] =
                            !state.waiting[m].is_empty() || state.in_flight(m) > 0;
                        self.state = state;
                        if (was && !self.state.pending_mutations[m]) || shown {
                            result = self
                                .turn(Cause::Edit("refused queue ask".into()), |_, _, _, _| Ok(()));
                            if result != Verdict::Accepted {
                                self.refused_projection = Some(Box::new(published));
                                if shown {
                                    let failure = exact_runner::runner::reconciliation_failure(
                                        self.last_refusal.as_deref().unwrap(),
                                    );
                                    for r in self.plan.mutations[m].refreshes.iter() {
                                        let r = self.plan.mutation_refreshe(r).resource.0 as usize;
                                        if !self.state.resources[r].force {
                                            continue;
                                        }
                                        let resource = &mut self.state.resources[r];
                                        resource.force = false;
                                        resource.failed = Some(failure.clone());
                                        if let Some(ticket) = resource.ticket.take() {
                                            self.state.issued.get_mut(&ticket).unwrap().1 =
                                                Verdict::Cancelled;
                                            self.cancelled.push(ticket);
                                        }
                                    }
                                    result = self.turn(
                                        Cause::Edit("refused reconciliation".into()),
                                        |_, _, _, _| Ok(()),
                                    );
                                }
                            }
                        }
                    }
                    self.arm_queues(false);
                }
                self.scheduled = None;
                if result != Verdict::Accepted {
                    return result;
                }
            } else if let Some((m, at)) = continuation {
                let (action, _) = self.state.armed.remove(&m).unwrap();
                self.scheduled = Some(at);
                let verdict = self.turn(
                    Cause::Edit(format!(
                        "then {}",
                        self.plan.str(self.plan.action(action).name)
                    )),
                    |me, state, _, router| me.action(state, router, action, &[], &[]),
                );
                self.scheduled = None;
                if verdict != Verdict::Accepted {
                    #[cfg(test)]
                    if self.seed == Some(acceptance::Seed::ThenDrain) {
                        self.land();
                    }
                    return verdict;
                }
            } else {
                return Verdict::Accepted;
            }
        }
    }
    fn arm_queues(&mut self, stood: bool) {
        if stood && !self.state.stalled.is_empty() {
            let basis = self.queue_basis();
            self.state.stalled.retain(|_, old| {
                !old.changed_from(&basis.slots, &basis.derives, (&basis.resources).into())
            });
        }
        for m in 0..self.state.waiting.len() {
            if !self.state.waiting[m].is_empty()
                && exact_runner::runner::mutation_idle(
                    self.state.in_flight(m) > 0,
                    self.state.armed.contains_key(&m),
                    self.state.next_due[m].is_finite(),
                    self.state.stalled.contains_key(&m),
                )
            {
                #[cfg(test)]
                let at = if self.seed == Some(acceptance::Seed::HeadTime) {
                    self.clock
                } else {
                    self.scheduled.unwrap_or(self.clock)
                };
                #[cfg(not(test))]
                let at = self.scheduled.unwrap_or(self.clock);
                self.state.next_due[m] = at;
            }
        }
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
        #[cfg(test)]
        for row in self.plan.derives.iter().filter(|r| r.body == code) {
            acceptance::record::evaluation(self, row.name);
        }
        self.evaluate(state, router, code, (frames, params), &[])
            .map(|o| o.value)
    }
    #[allow(unexpected_cfgs)]
    fn event(
        &self,
        state: &mut State,
        router: Option<&dyn Routing>,
        tree: Option<&Tree>,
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
            #[cfg(exact_native)]
            Event::Native { .. } => return Err("native input requires the interim".into()),
            #[cfg(exact_native)]
            Event::Submit { .. } => return Err("native field submit requires the interim".into()),
            Event::Back => unreachable!(),
            Event::Scroll { .. } => return Err("scroll is not supported by this executor".into()),
            Event::Clock { .. } => return Err("clock is not supported by this executor".into()),
            Event::Shown { .. } | Event::Observed { .. } => {
                return Err("presented input is not supported by this executor".into())
            }
        };
        let tree = tree.ok_or("open the app before input")?;
        let (site, frames) = tree
            .find(node, |n| self.kernel.node(n).and_then(|n| n.parent), &mut 0)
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
        for (slot, value) in out
            .writes
            .iter()
            .map(|(s, v)| (s, v))
            .chain(out.row_writes.iter().map(|(s, v, _)| (s, v)))
        {
            if !value.conforms(&self.plan, self.plan.slots[*slot as usize].ty) {
                return Err("an instance state value does not conform to its declared type".into());
            }
        }
        for (slot, value, row) in out.row_writes {
            if !state
                .row_writes
                .iter()
                .any(|(s, _, r)| *s == slot && std::rc::Rc::ptr_eq(r, &row))
            {
                state.row_writes.push((
                    slot,
                    row.borrow().get(&slot).cloned().unwrap_or(Value::Unit),
                    row.clone(),
                ));
            }
            row.borrow_mut().insert(slot, value);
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
        prepare: impl FnOnce(
            &Self,
            &mut State,
            Option<&Tree>,
            Option<&dyn Routing>,
        ) -> Result<(), String>,
    ) -> Verdict {
        #[cfg(test)]
        if matches!(cause, Cause::Deliver(_)) {
            use std::mem;
            let [mut entries, mut bytes] = self.reply_clone_counts.get();
            entries += self.state.issued.len();
            if let Some(entry) = self.state.issued.values().next() {
                let extra = mem::size_of_val(entry) - mem::size_of::<(Target, Verdict)>();
                bytes += extra * self.state.issued.len();
            }
            if self.seed_owner_copy {
                let owners: Vec<_> = self.state.issued.keys().copied().collect();
                bytes += mem::size_of_val(owners.as_slice());
                std::hint::black_box(owners);
            }
            self.reply_clone_counts.set([entries, bytes]);
        }
        let mut candidate = self.state.clone();
        candidate.memo.clear_instances();
        candidate.memo.begin();
        candidate.memo.before_clock = Some(candidate.now_ms);
        candidate.now_ms = self.clock;
        #[cfg(test)]
        if self.seed == Some(acceptance::Seed::Clock) {
            candidate.now_ms = 0.0;
        }
        candidate.retheme = false;
        candidate.input = None;
        candidate.staged.clear();
        candidate.row_writes.clear();
        candidate.commands.clear();
        #[cfg(debug_assertions)]
        candidate.assignments.clear();
        let mut released = vec![];
        let mut cancelled = vec![];
        let result: Result<(), String> = (|| {
            let router = self.router()?;
            let tree = self
                .tree
                .as_ref()
                .map(Tree::candidate)
                .transpose()
                .map_err(|e| format!("candidate tree: {e:?}"))?;
            prepare(self, &mut candidate, tree.as_ref(), router.as_deref())?;
            candidate.memo.before_clock = None;
            self.settle(&mut candidate, router.as_deref())?;
            if !candidate.initialized {
                for (i, slot) in self.plan.slots.iter().enumerate().filter(|(_, s)| s.late) {
                    candidate.slots[i] =
                        self.value(&candidate, router.as_deref(), slot.init, &[], &[])?;
                }
                candidate.initialized = true;
            }
            #[cfg(test)]
            acceptance::prepare_seed(self, &mut candidate, router.as_deref())?;
            if candidate
                .slots
                .iter()
                .zip(&self.plan.slots)
                .any(|(v, s)| s.owner.is_none() && !v.conforms(&self.plan, s.ty))
            {
                return Err("a state value does not conform to its declared type".into());
            }
            let (tree, mut ids, ops) = state::prepare_tree(
                &candidate,
                &self.plan,
                &self.strings,
                router.as_deref(),
                tree,
                self.ids.candidate(),
            )?;
            let (mut visits, mut routes) = (vec![], vec![]);
            let url = if let Some(r) = router.as_deref() {
                let value = &candidate.slots[r.slot().0 as usize];
                let change = r.change(value).map_err(|e| format!("{e:?}"))?;
                (visits, routes) = change.map_or_else(Default::default, |c| (c.visits, c.routes));
                r.read(value)
                    .and_then(|v| exact_route::top(&v).map(|e| e.location()))
                    .ok_or("the router value is invalid")?
            } else {
                "/".into()
            };
            // A fragment belongs to the visit, outside the typed location codec.
            let url = self.canonical.map_or_else(|| Ok(url.clone()), |entry| {
                entry(&self.plan, Some(url.split('#').next().unwrap()))
                    .map(|canonical| canonical + url.find('#').map_or("", |i| &url[i..]))
            }).map_err(|e| e.to_string())?;
            self.commit_kernel(&ops)?;
            self.release(&candidate, &mut released, &mut cancelled);
            ids.retain(|v| self.kernel.node(v).is_some());
            self.ids = ids;
            (self.visits, self.routes) = (visits, routes);
            self.tree = Some(tree);
            self.url = url;
            self.host.retain(&self.kernel);
            Ok(())
        })();
        let verdict = if result.is_ok() {
            Verdict::Accepted
        } else {
            Verdict::CommitRefused
        };
        let writes = if verdict == Verdict::Accepted {
            let rows = self.tree.as_ref().unwrap().state_rows();
            let mut changed: Vec<_> = candidate
                .slots
                .iter()
                .zip(&self.state.slots)
                .enumerate()
                .filter(|(_, (a, b))| a != b)
                .map(|(slot, (v, _))| (slot as u32, v.clone()))
                .collect();
            changed.extend(candidate.row_writes.iter().filter_map(|(slot, old, row)| {
                let value = row.borrow().get(slot)?.clone();
                (value != *old && rows.iter().any(|(_, r)| std::rc::Rc::ptr_eq(r, row)))
                    .then_some((*slot, value))
            }));
            changed
                .into_iter()
                .map(|(slot, value)| {
                    #[cfg(debug_assertions)]
                    let source = candidate
                        .assignments
                        .get(&slot)
                        .and_then(|pc| self.at.as_mut().and_then(|at| at.locate(*pc, true)));
                    #[cfg(not(debug_assertions))]
                    let source = None;
                    Write {
                        slot: self.plan.str(self.plan.slots[slot as usize].name).into(),
                        value: json(&value),
                        source,
                    }
                })
                .collect()
        } else {
            vec![]
        };
        candidate.row_writes.clear();
        #[allow(unused_mut)]
        let mut candidate_reads = candidate.memo.named_reads();
        #[cfg(test)]
        acceptance::finish(
            self,
            (&candidate, verdict, &writes, &cause),
            &mut candidate_reads,
        );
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
            self.refused_projection = None;
        }
        self.arm_queues(verdict == Verdict::Accepted);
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
            arrival: None,
        });
        self.last_refusal = result.as_ref().err().cloned();
        #[cfg(test)]
        acceptance::record::finish(self);
        if let Err(error) = result {
            eprintln!("commit refused: {error}; repair the input and retry");
        }
        verdict
    }
}

impl Shell {
    /// A reply whose commit was refused is spent (LLP 1172.005 E12): the
    /// carrier delivers once, so left queued it would be pending for ever.
    /// It is consumed and its target marked failed with the refusal's cause,
    /// never asked again. That is bookkeeping, as finishing stale transport
    /// is; showing it is a commit of its own, which may refuse in turn.
    fn spend(&mut self, ticket: Ticket, target: &Target) {
        let why = self
            .last_refusal
            .clone()
            .expect("a refused turn names its cause");
        let mut state = self.state.clone();
        state.issued.get_mut(&ticket).unwrap().1 = Verdict::Consumed;
        self.settle_target(&mut state, target, Err(Failure::error(why)))
            .expect("a failure always settles its target");
        #[cfg(test)]
        acceptance::spend_seed(self, &mut state);
        self.state = state;
        self.turn(Cause::Deliver(ticket), |_, _, _, _| Ok(()));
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
        let verdict = self
            .state
            .reply_epoch
            .admit(self.session, &c.0, &c.1, |ticket| {
                self.state
                    .issued
                    .get(&ticket)
                    .map(|(_, status)| (ticket, *status))
            });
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
                arrival: None,
            });
            return verdict;
        }
        let target = self.state.issued[&c.0.ticket].0.clone();
        let mut succeeded = false;
        let verdict = self.turn(Cause::Deliver(c.0.ticket), |me, state, _, _| {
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
        if verdict != Verdict::Accepted {
            self.spend(c.0.ticket, &target);
        }
        if let Target::Mutation(m, _, _) = target {
            if let Some(action) = exact_runner::runner::mutation_then(
                verdict == Verdict::Accepted,
                succeeded,
                self.plan.mutations[m].then,
            ) {
                self.state
                    .armed
                    .insert(m, (action, self.scheduled.unwrap_or(self.clock)));
                self.state.next_due[m] = f64::INFINITY;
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
        let verdict = self.turn(Cause::Open(url.into()), |me, state, _, router| {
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

#[cfg(test)]
#[path = "../tests/completions/identity.rs"]
mod completion_identity;
