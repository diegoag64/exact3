//! The bounded walk: breadth first from each root URL, over the inputs the scene offers in
//! each state (a press on each control that takes one, and Back). A fork is a replay: each
//! state is reached by building a fresh engine and replaying its inputs from launch.
use crate::key::{self, Observed};
use crate::world::World;
use crate::Options;
use exact_engine_api::{Engine, Event, Verdict};
use exact_session::{Carries, Provenance, Resolved};
use exact_session_verify_api::{Merge, Walked};
use std::collections::{BTreeSet, VecDeque};
use std::fmt::{self, Display, Formatter};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Instant;

/// One input the walk issues, as the record names a target by node.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Open(String),
    Press(u32),
    Back,
}

impl Display for Input {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match self {
            Input::Open(url) => write!(f, "open {url}"),
            Input::Press(node) => write!(f, "press node {node}"),
            Input::Back => write!(f, "back"),
        }
    }
}

/// A state the walk visited: the inputs that first reached it, and what it showed.
pub struct Seen {
    pub path: Vec<Input>,
    pub observed: Observed,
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
}

#[derive(Default)]
struct Found {
    states: Vec<Seen>,
    refused: Vec<(String, String)>,
    panicked: Vec<(Vec<Input>, String)>,
    declined: Vec<(Vec<Input>, String)>,
    queue: VecDeque<usize>,
    seen: BTreeSet<u64>,
    events: u64,
    cut: u64,
}

/// What one replay gave: the state with its path, why it reached none, or nothing when the
/// engine panicked (kept apart).
type Ran = Option<Result<(Vec<Input>, Observed), String>>;

impl Found {
    /// [`run`], keeping a panic of the engine as what that path does.
    fn run<E, M>(
        &mut self,
        make: &M,
        world: &mut World,
        path: Vec<Input>,
        router: &str,
    ) -> Result<Ran, String>
    where
        E: Engine + Carries + Resolved + Provenance,
        M: Fn() -> Result<E, String>,
    {
        let ran = catch_unwind(AssertUnwindSafe(|| run(make, world, &path, router)));
        match ran {
            Ok(ran) => Ok(ran?.map(|observed| (path, observed)).into()),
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
    fn visit(&mut self, path: Vec<Input>, observed: Observed, options: &Options) {
        if options.merge == Merge::Key && !self.seen.insert(observed.key) {
            return;
        }
        if self.states.len() as u64 >= options.budget {
            self.cut += 1;
            return;
        }
        self.queue.push_back(self.states.len());
        self.states.push(Seen { path, observed });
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
    router: &str,
    options: &Options,
) -> Result<Walk, String>
where
    E: Engine + Carries + Resolved + Provenance,
    M: Fn() -> Result<E, String>,
{
    let start = Instant::now();
    let mut found = Found::default();
    for url in roots {
        let path = vec![Input::Open(url.clone())];
        match found.run(make, world, path, router)? {
            Some(Ok((path, observed))) => found.visit(path, observed, options),
            Some(Err(why)) => found.refused.push((url.clone(), why)),
            None => {}
        }
    }
    while let Some(at) = found.queue.pop_front() {
        if depth(&found.states[at].path) >= options.depth {
            continue;
        }
        let state = &found.states[at];
        let offered =
            (state.observed.presses.iter().map(|&n| Input::Press(n))).chain([Input::Back]);
        for input in offered.collect::<Vec<_>>() {
            found.events += 1;
            let mut path = found.states[at].path.clone();
            path.push(input);
            // An input the engine did not accept changed nothing, so it reaches no state.
            match found.run(make, world, path.clone(), router)? {
                Some(Ok((path, observed))) => found.visit(path, observed, options),
                Some(Err(why)) => found.declined.push((path, why)),
                None => {}
            }
        }
    }
    let Found { states, refused, panicked, declined, events, mut cut, .. } = found;
    if options.seed == Some(crate::Seed::CutClaimsWhole) {
        cut = 0;
    }
    let deepest = states.iter().map(|s| depth(&s.path)).max().unwrap_or(0);
    let walked = Walked {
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
            "Back".into(),
            "each declared route's URL, opened from launch".into(),
        ],
        fixed: world.fixed(),
        elapsed_ms: start.elapsed().as_millis() as u64,
    };
    Ok(Walk { states, refused, panicked, declined, walked })
}

/// Build a fresh engine and replay `path`: the state it reaches, or why its last input
/// reached none (a refused open, or an input the engine did not accept). An earlier input
/// that is not accepted is an error: its path was accepted when the walk found it.
pub fn run<E, M>(
    make: &M,
    world: &mut World,
    path: &[Input],
    router: &str,
) -> Result<Result<Observed, String>, String>
where
    E: Engine + Carries + Resolved + Provenance,
    M: Fn() -> Result<E, String>,
{
    let mut engine = make()?;
    let mut work = key::Work::default();
    for (i, input) in path.iter().enumerate() {
        let before = engine.turns(0).len();
        let verdict = match input {
            Input::Open(url) => match engine.open(url) {
                Ok(_) => Verdict::Accepted,
                Err(r) => return Ok(Err(format!("{}: {}", r.detail, r.fix))),
            },
            Input::Press(node) => post(&mut engine, Event::Press { node: *node }),
            Input::Back => post(&mut engine, Event::Back),
        };
        let turn = engine.turns(before as u64).first().map(|t| (t.index, t.verdict));
        let turned = turn.map(|t| t.1);
        world.settle(&mut engine, &mut work)?;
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
    let tables = engine.resolved().and_then(|t| t.ok_or("the app has no root".into()));
    let writes = engine.turns(0).into_iter().flat_map(|t| t.writes);
    let writes = writes.map(|w| (w.slot, w.value));
    let observed =
        key::observe(engine.url(), tables.and_then(key::snapshot), writes, work, router)?;
    Ok(Ok(observed))
}

fn post<E: Engine>(engine: &mut E, event: Event) -> Verdict {
    match engine.post(event) {
        Verdict::Queued => engine.run(),
        refused => refused,
    }
}
