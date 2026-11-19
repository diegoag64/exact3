//! The bounded walk: breadth first from each root URL, over the inputs the scene offers in
//! each state (a press on each control that takes one, a scroll to the end of each list and
//! scroll view, and Back). A fork is a replay: each
//! state is reached by building a fresh engine and replaying its inputs from launch.
use crate::child::Journal;
use crate::key::{self, Observed};
use crate::world::{CallReleases, Released, World};
use crate::{requests, results, urls, Options};
use exact_engine_api::{Deadline, Deadlines, Engine, Event, ScrollMotion, Verdict};
use exact_engine_interim::{Answering, Calling, Interim};
use exact_session::{Carries, Provenance, Resolved};
use exact_session_verify_api::{Merge, Walked};
use std::collections::{BTreeSet, VecDeque};
use std::fmt::{self, Display, Formatter};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Instant;

/// Facts this verifier reads from the engine, including inputs that a scene cannot offer.
pub trait Inspect {
    fn scrollable(&self) -> Vec<u32>;
    fn deadline(&self) -> Option<Deadline>;
    fn scene(&mut self, schema: key::Schema) -> Result<key::Snapshot, String>;
    fn failure_read(
        &mut self,
        target: requests::Target,
        schema: key::Schema,
    ) -> Result<bool, String>;
}

impl Inspect for Interim {
    fn scrollable(&self) -> Vec<u32> {
        Interim::scrollable(self)
    }
    fn deadline(&self) -> Option<Deadline> {
        Deadlines::deadline(self)
    }
    fn scene(&mut self, schema: key::Schema) -> Result<key::Snapshot, String> {
        schema.read(self)
    }
    fn failure_read(
        &mut self,
        target: requests::Target,
        schema: key::Schema,
    ) -> Result<bool, String> {
        requests::failure_read(self, target, schema)
    }
}

impl<S: Answering> Inspect for Calling<S> {
    fn scrollable(&self) -> Vec<u32> {
        Calling::scrollable(self)
    }
    fn deadline(&self) -> Option<Deadline> {
        Deadlines::deadline(self)
    }
    fn scene(&mut self, schema: key::Schema) -> Result<key::Snapshot, String> {
        schema.read(self)
    }
    fn failure_read(
        &mut self,
        target: requests::Target,
        schema: key::Schema,
    ) -> Result<bool, String> {
        requests::failure_read(self, target, schema)
    }
}

/// One input the walk issues, as the record names a target by node.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Open(String),
    Press(u32),
    /// A scroll to the end of a list or scroll view, which runs its edge actions.
    Scroll(u32),
    Back,
    Timer(f64),
}

impl Input {
    /// The event that issues it after an open.
    pub fn event(&self) -> Option<Event> {
        match self {
            Input::Open(_) => None,
            Input::Press(node) => Some(Event::Press { node: *node }),
            Input::Scroll(node) => {
                Some(Event::Scroll { node: *node, motion: ScrollMotion::End, position: None })
            }
            Input::Back => Some(Event::Back),
            Input::Timer(by_ms) => Some(Event::Clock { by_ms: Some(*by_ms) }),
        }
    }
}

impl Display for Input {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match self {
            Input::Open(url) => write!(f, "open {url}"),
            Input::Press(node) => write!(f, "press node {node}"),
            Input::Scroll(node) => write!(f, "scroll node {node} to its end"),
            Input::Back => write!(f, "back"),
            Input::Timer(by_ms) => write!(f, "clock +{by_ms}"),
        }
    }
}

/// A state the walk visited: the inputs that first reached it, and what it showed.
pub struct Seen {
    pub path: Vec<Input>,
    pub observed: Observed,
    deadline: Option<Deadline>,
}

pub struct Walk {
    pub states: Vec<Seen>,
    /// Each root URL whose open was refused, with why.
    pub refused: Vec<(String, String)>,
    /// Each input sequence on which the engine panicked, with its message.
    pub panicked: Vec<(Vec<Input>, String)>,
    /// Each input sequence whose last input the engine refused, with why.
    pub declined: Vec<(Vec<Input>, String)>,
    pub walked: Walked,
    pub scene_limits: Vec<String>,
    pub urls: urls::Checks,
    pub requests: requests::Checks,
    pub results: results::Checks,
    #[cfg(test)]
    timer_steps: u64,
}

#[derive(Default)]
struct Found {
    states: Vec<Seen>,
    refused: Vec<(String, String)>,
    panicked: Vec<(Vec<Input>, String)>,
    declined: Vec<(Vec<Input>, String)>,
    queue: VecDeque<usize>,
    seen: BTreeSet<(u64, Option<(u64, u64)>)>,
    events: u64,
    cut: u64,
    #[cfg(test)]
    timer_steps: u64,
    urls: urls::Checks,
    requests: requests::Checks,
    results: results::Checks,
}

/// What one replay gave: the state with its path, why it reached none, or nothing when the
/// engine panicked (kept apart).
struct Fork<E: Engine> {
    observed: Observed,
    engine: E,
    released: Released<E::Capability>,
}

type Ran<E> = Option<Result<(Vec<Input>, Fork<E>), String>>;

pub struct Context<'a> {
    pub router: &'a str,
    pub journal: &'a Journal,
    pub urls: &'a urls::Projection<'a>,
    pub plan: &'a exact_plan::Plan,
    pub schema: key::Schema,
}

impl<'a> Context<'a> {
    pub fn new(
        router: &'a str,
        journal: &'a Journal,
        urls: &'a urls::Projection<'a>,
        plan: &'a exact_plan::Plan,
    ) -> Self {
        Self { router, journal, urls, plan, schema: key::Schema::of(plan) }
    }

    pub fn probe<T>(&self, name: &str, run: impl FnOnce() -> T) -> Result<T, String> {
        if let Some(why) = self.journal.panicked(name) {
            return Err(format!("the engine panicked ({why})"));
        }
        self.journal.fork(name);
        let result = catch_unwind(AssertUnwindSafe(run));
        self.journal.done();
        result.map_err(|_| "the engine panicked".into())
    }
}

impl Found {
    /// [`run`], keeping a panic of the engine as what that path does.
    fn run<E, M>(
        &mut self,
        make: &M,
        world: &mut World,
        path: Vec<Input>,
        ctx: &Context<'_>,
    ) -> Result<Ran<E>, String>
    where
        E: Engine + Carries + Resolved + Provenance + Inspect,
        M: Fn() -> Result<E, String>,
    {
        // A fork that ended an earlier process (a release build's child) is not run again.
        let named = crate::facts::joined(&path);
        if let Some(message) = ctx.journal.panicked(&named) {
            self.panicked.push((path, message.clone()));
            return Ok(None);
        }
        ctx.journal.fork(&named);
        let ran = catch_unwind(AssertUnwindSafe(|| run(make, world, &path, ctx)));
        ctx.journal.done();
        match ran {
            Ok(ran) => Ok(ran?.map(|reached| (path, reached)).into()),
            Err(panic) => {
                let message = panic.downcast_ref::<String>().cloned();
                let message =
                    message.or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()));
                self.panicked
                    .push((path, message.unwrap_or_else(|| "a panic without a message".into())));
                Ok(None)
            }
        }
    }

    /// Keep a state, unless the walk merges it with one it has or its budget is spent.
    fn visit<E, M>(
        &mut self,
        (path, Fork { mut observed, engine, released }): (Vec<Input>, Fork<E>),
        (make, world, ctx): (&M, &mut World, &Context<'_>),
        options: &Options,
    ) where
        E: Engine + Carries + Resolved + Provenance + Inspect,
        M: Fn() -> Result<E, String>,
    {
        let deadline = if ctx.plan.timers.is_empty() { None } else { engine.deadline() };
        let time = deadline.map(|d| (d.at_ms.to_bits(), d.now_ms.to_bits()));
        if options.merge == Merge::Key && !self.seen.insert((observed.key, time)) {
            return;
        }
        if self.states.len() as u64 >= options.budget {
            self.cut += 1;
            return;
        }
        self.queue.push_back(self.states.len());
        if options.seed == Some(crate::Seed::SceneSkipsUnread) {
            observed.unread = None;
        }
        let state = Seen { path, observed, deadline };
        self.urls.check(&engine, &state, make, world, ctx, options.seed);
        self.requests.check::<E, M>(&state, &released, make, world, ctx, options.seed);
        self.results.check::<E, M>(&state, &released, make, world, ctx, options);
        self.states.push(state);
    }
}

/// Inputs after the open; the root is depth 0.
fn depth(path: &[Input]) -> u32 {
    path.len() as u32 - 1
}

/// Walk from each root within `options`' bound.
pub fn walk<E, M>(
    make: &M,
    world: &mut World,
    roots: &[String],
    ctx: &Context<'_>,
    options: &Options,
) -> Result<Walk, String>
where
    E: Engine + Carries + Resolved + Provenance + Inspect,
    M: Fn() -> Result<E, String>,
{
    let start = Instant::now();
    let mut found = Found::default();
    for url in roots {
        let path = vec![Input::Open(url.clone())];
        match found.run(make, world, path, ctx)? {
            Some(Ok(reached)) => found.visit(reached, (make, world, ctx), options),
            Some(Err(why)) => found.refused.push((url.clone(), why)),
            None => {}
        }
    }
    while let Some(at) = found.queue.pop_front() {
        if depth(&found.states[at].path) >= options.depth {
            continue;
        }
        let state = &found.states[at];
        let presses = state.observed.presses.iter().map(|&n| Input::Press(n));
        let scrolls = state.observed.scrolls.iter().map(|&n| Input::Scroll(n));
        let timer = if options.seed == Some(crate::Seed::TimerSkipsDeadline) {
            None
        } else {
            state.deadline.map(|d| Input::Timer((d.at_ms - d.now_ms).max(0.)))
        };
        #[cfg(test)]
        let duplicate =
            timer.clone().filter(|_| options.seed == Some(crate::Seed::TimerExtraInput));
        #[cfg(not(test))]
        let duplicate = None;
        let offered = presses.chain(scrolls).chain([Input::Back]).chain(timer).chain(duplicate);
        for input in offered.collect::<Vec<_>>() {
            found.events += 1;
            #[cfg(test)]
            if matches!(input, Input::Timer(_)) {
                found.timer_steps += 1;
            }
            let mut path = found.states[at].path.clone();
            path.push(input);
            // An input the engine did not accept changed nothing, so it reaches no state.
            match found.run(make, world, path.clone(), ctx)? {
                Some(Ok(reached)) => found.visit(reached, (make, world, ctx), options),
                Some(Err(why)) => found.declined.push((path, why)),
                None => {}
            }
        }
    }
    #[cfg(test)]
    let timer_steps = found.timer_steps;
    let Found {
        states, refused, panicked, declined, events, mut cut, urls, requests, results, ..
    } = found;
    if options.seed == Some(crate::Seed::CutClaimsWhole) {
        cut = 0;
    }
    let deepest = states.iter().map(|s| depth(&s.path)).max().unwrap_or(0);
    let mut walked = Walked {
        roots: roots.to_vec(),
        depth: options.depth,
        budget: options.budget,
        states: states.len() as u64,
        deepest,
        events,
        cut,
        merge: options.merge,
        varied: vec![
            "a press on each control that takes one".into(),
            "a scroll to the end of each list and scroll view".into(),
            "Back".into(),
            "each declared route's URL, opened from launch".into(),
        ],
        fixed: world.fixed(),
        elapsed_ms: start.elapsed().as_millis() as u64,
    };
    if !ctx.plan.timers.is_empty() {
        walked.fixed.retain(|what| what != "time");
        walked.fixed.push("the clock moves only to the next deadline".into());
        walked.varied.push("advance to the next engine deadline for declared timers".into());
    }
    let scene_limits = states
        .iter()
        .filter_map(|s| s.observed.unread.as_deref())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|why| format!("unread scene part: {why}"))
        .collect();
    Ok(Walk {
        states,
        refused,
        panicked,
        declined,
        walked,
        scene_limits,
        urls,
        requests,
        results,
        #[cfg(test)]
        timer_steps,
    })
}

/// Build a fresh engine and replay `path`: the state it reaches, or why its last input
/// reached none (a refused open, or an input the engine did not accept). An earlier input
/// that is not accepted is an error: its path was accepted when the walk found it.
fn run<E, M>(
    make: &M,
    world: &mut World,
    path: &[Input],
    ctx: &Context<'_>,
) -> Result<Result<Fork<E>, String>, String>
where
    E: Engine + Carries + Resolved + Provenance + Inspect,
    M: Fn() -> Result<E, String>,
{
    let mut engine = make()?;
    let released = match drive(&mut engine, world, path)? {
        Ok(work) => work,
        Err(why) => return Ok(Err(why)),
    };
    let observed = observe(&mut engine, released.key(), ctx)?;
    Ok(Ok(Fork { observed, engine, released }))
}

pub fn observe<E>(engine: &mut E, work: key::Work, ctx: &Context<'_>) -> Result<Observed, String>
where
    E: Engine + Resolved + Inspect,
{
    let shown = engine.scene(ctx.schema);
    let writes = engine.turns(0).into_iter().flat_map(|t| t.writes);
    key::observe(
        engine.url(),
        shown,
        writes.map(|w| (w.slot, w.value)),
        work,
        ctx.router,
        engine.scrollable(),
    )
}

pub fn drive<E>(
    engine: &mut E,
    world: &mut World,
    path: &[Input],
) -> Result<Result<Released<E::Capability>, String>, String>
where
    E: Engine + Carries + Provenance,
{
    drive_calls(engine, world, path, CallReleases::default())
}

pub fn drive_calls<E>(
    engine: &mut E,
    world: &mut World,
    path: &[Input],
    calls: CallReleases<E::Capability>,
) -> Result<Result<Released<E::Capability>, String>, String>
where
    E: Engine + Carries + Provenance,
{
    let mut work = Released::default();
    work.calls = calls;
    let mut next_turn = 0;
    for (i, input) in path.iter().enumerate() {
        let verdict = match input {
            Input::Open(url) => match engine.open(url) {
                Ok(_) => Verdict::Accepted,
                Err(r) => return Ok(Err(format!("{}: {}", r.detail, r.fix))),
            },
            other => post(engine, other.event().ok_or("an open after launch")?),
        };
        let turns = engine.turns(next_turn);
        let turn = turns.first().map(|t| (t.index, t.verdict));
        next_turn += turns.len() as u64;
        let turned = turn.map(|t| t.1);
        work.latest.clear();
        work.calls.latest.clear();
        world.settle(engine, &mut work)?;
        if i + 1 < path.len() {
            next_turn += engine.turns(next_turn).len() as u64;
        }
        if verdict != Verdict::Accepted || turned != Some(Verdict::Accepted) {
            let refusal = turn.and_then(|(index, _)| engine.detail(index)?.refusal);
            let why = refusal
                .map_or(format!("{verdict:?}, turn {turned:?}"), |r| format!("{turned:?}, {r}"));
            let why = format!("`{input}` was not accepted: {why}");
            match i + 1 == path.len() {
                true => return Ok(Err(why)),
                false => return Err(format!("the replay diverged: {why}")),
            }
        }
    }
    Ok(Ok(work))
}

pub fn post<E: Engine>(engine: &mut E, event: Event) -> Verdict {
    match engine.post(event) {
        Verdict::Queued => engine.run(),
        refused => refused,
    }
}

#[cfg(test)]
#[path = "walk_tests.rs"]
mod tests;
