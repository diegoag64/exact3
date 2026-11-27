//! Asynchronous module evaluation against a test-only model of ECMA-262
//! §16.2.1.5.3 with its job queue: InnerModuleEvaluation counts pending
//! asynchronous dependencies, ExecuteAsyncModule runs a body with top-level
//! await, AsyncModuleExecutionFulfilled runs as a reaction job and executes
//! the available ancestors in [[AsyncEvaluationOrder]], and
//! AsyncModuleExecutionRejected caches one error on every waiting ancestor.
//! Generated graphs of two to eight modules mix static cycles, top-level
//! awaits that settle, reject or never settle, throws and literal dynamic
//! imports; each import runs in its own turn beside a fork and a restored
//! checkpoint, and the log (evaluation order, each import's outcome and
//! error identity) equals the model's.
use exact_js_compile::compile_graph;
use exact_js_syntax::modules::{link, Source};
use exact_js_vm::Realm;
use exact_js_vm_api::*;
use std::collections::VecDeque;

struct Local;
impl Host for Local {
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
        panic!("unexpected host post");
    }
    fn call_sync(&mut self, _: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        panic!("unexpected synchronous host call");
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Await {
    No,
    Once,
    Never,
}

struct Graph {
    deps: Vec<Vec<usize>>,
    throws: Vec<bool>,
    waits: Vec<Await>,
    targets: Vec<usize>,
}

fn generate(seed: u64) -> Graph {
    let mut state = seed.wrapping_mul(0x9e3779b97f4a7c15) | 1;
    let mut below = |n: u64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((state >> 33) % n) as usize
    };
    let n = 2 + below(7);
    let deps = (0..n)
        .map(|m| (0..n).filter(|&d| d != m && below(10) < 3).collect())
        .collect();
    let throws = (0..n).map(|_| below(5) == 0).collect();
    let waits = (0..n)
        .map(|_| match below(10) {
            0..=3 => Await::Once,
            4 => Await::Never,
            _ => Await::No,
        })
        .collect();
    let targets = (0..1 + below(4)).map(|_| below(n as u64)).collect();
    Graph {
        deps,
        throws,
        waits,
        targets,
    }
}

fn module_text(g: &Graph, m: usize) -> String {
    let mut text = String::new();
    for d in &g.deps[m] {
        text.push_str(&format!("import './m{d}.js';\n"));
    }
    match g.waits[m] {
        Await::No => {}
        Await::Once => text.push_str("await 0;\n"),
        Await::Never => text.push_str("await new Promise(() => {});\n"),
    }
    text.push_str(&format!("(globalThis.log ??= []).push('{m}');\n"));
    if g.throws[m] {
        text.push_str(&format!("throw new Error('e{m}');\n"));
    }
    text
}

fn driver(g: &Graph) -> String {
    let mut text = String::from(
        "const firsts = {};
         let outcomes = [];
         function describe(e) {
             const same = (firsts[e.message] ??= e) === e;
             return e.message + (same ? '' : '!');
         }
         export function log() { return (globalThis.log ?? []).join('') + '|' + outcomes.slice().sort().join(','); }\n",
    );
    for (i, t) in g.targets.iter().enumerate() {
        text.push_str(&format!(
            "export function import{i}() {{ import('./m{t}.js').then(() => outcomes.push('{i}ok'), e => outcomes.push('{i}' + describe(e))); }}\n"
        ));
    }
    text
}

#[derive(Clone, Copy, PartialEq)]
enum Status {
    New,
    Evaluating,
    EvaluatingAsync,
    Evaluated,
}

enum Job {
    Resume(usize),
    Fulfilled(usize),
    Rejected(usize, usize),
}

/// The specification's records, one job queue, and what the driver logs.
struct Model<'g> {
    g: &'g Graph,
    status: Vec<Status>,
    error: Vec<Option<usize>>,
    index: Vec<usize>,
    ancestor: Vec<usize>,
    order: Vec<Option<usize>>,
    pending: Vec<usize>,
    parents: Vec<Vec<usize>>,
    root: Vec<usize>,
    capability: Vec<Option<usize>>,
    counter: usize,
    jobs: VecDeque<Job>,
    log: String,
    outcomes: Vec<String>,
    turns: Vec<(usize, Option<Result<(), usize>>)>,
}

impl Model<'_> {
    fn execute_async(&mut self, m: usize) {
        if self.g.waits[m] == Await::Once {
            self.jobs.push_back(Job::Resume(m));
        }
    }

    /// ExecuteModule of a module without top-level await.
    fn execute(&mut self, m: usize) -> Result<(), usize> {
        self.log.push_str(&m.to_string());
        if self.g.throws[m] {
            Err(m)
        } else {
            Ok(())
        }
    }

    fn inner(&mut self, m: usize, stack: &mut Vec<usize>, mut next: usize) -> Result<usize, usize> {
        match self.status[m] {
            Status::EvaluatingAsync | Status::Evaluated => {
                return self.error[m].map_or(Ok(next), Err);
            }
            Status::Evaluating => return Ok(next),
            Status::New => {}
        }
        self.status[m] = Status::Evaluating;
        self.index[m] = next;
        self.ancestor[m] = next;
        self.pending[m] = 0;
        next += 1;
        stack.push(m);
        for &d in &self.g.deps[m].clone() {
            next = self.inner(d, stack, next)?;
            let mut required = d;
            if self.status[d] == Status::Evaluating {
                self.ancestor[m] = self.ancestor[m].min(self.ancestor[d]);
            } else {
                required = self.root[d];
                if let Some(e) = self.error[required] {
                    return Err(e);
                }
            }
            if self.order[required].is_some() {
                self.pending[m] += 1;
                self.parents[required].push(m);
            }
        }
        if self.pending[m] > 0 || self.g.waits[m] != Await::No {
            self.order[m] = Some(self.counter);
            self.counter += 1;
            if self.pending[m] == 0 {
                self.execute_async(m);
            }
        } else {
            self.execute(m)?;
        }
        if self.ancestor[m] == self.index[m] {
            while let Some(done) = stack.pop() {
                self.status[done] = if self.order[done].is_none() {
                    Status::Evaluated
                } else {
                    Status::EvaluatingAsync
                };
                self.root[done] = m;
                if done == m {
                    break;
                }
            }
        }
        Ok(next)
    }

    fn settle(&mut self, m: usize, outcome: Result<(), usize>) {
        if let Some(turn) = self.capability[m] {
            if self.turns[turn].1.is_none() {
                self.turns[turn].1 = Some(outcome);
            }
            for (t, slot) in self.turns.iter_mut() {
                if *t == m && slot.is_none() {
                    *slot = Some(outcome);
                }
            }
        }
    }

    fn gather(&mut self, m: usize, list: &mut Vec<usize>) {
        for p in self.parents[m].clone() {
            if !list.contains(&p) && self.error[self.root[p]].is_none() {
                self.pending[p] -= 1;
                if self.pending[p] == 0 {
                    list.push(p);
                    if self.g.waits[p] == Await::No {
                        self.gather(p, list);
                    }
                }
            }
        }
    }

    fn fulfilled(&mut self, m: usize) {
        if self.status[m] == Status::Evaluated {
            return;
        }
        self.order[m] = None;
        self.status[m] = Status::Evaluated;
        self.settle(m, Ok(()));
        let mut list = Vec::new();
        self.gather(m, &mut list);
        list.sort_by_key(|&p| self.order[p]);
        for p in list {
            if self.status[p] == Status::Evaluated {
                continue;
            }
            if self.g.waits[p] != Await::No {
                self.execute_async(p);
            } else {
                match self.execute(p) {
                    Err(e) => self.rejected(p, e),
                    Ok(()) => {
                        self.status[p] = Status::Evaluated;
                        self.order[p] = None;
                        self.settle(p, Ok(()));
                    }
                }
            }
        }
    }

    fn rejected(&mut self, m: usize, e: usize) {
        if self.status[m] == Status::Evaluated {
            return;
        }
        self.error[m] = Some(e);
        self.status[m] = Status::Evaluated;
        for p in self.parents[m].clone() {
            self.rejected(p, e);
        }
        self.settle(m, Err(e));
    }

    /// One turn: a dynamic import of `target`, its jobs drained.
    fn import(&mut self, turn: usize, target: usize) {
        let mut module = target;
        if matches!(
            self.status[module],
            Status::EvaluatingAsync | Status::Evaluated
        ) {
            module = self.root[module];
        }
        self.turns.push((module, None));
        if self.capability[module].is_none() {
            self.capability[module] = Some(turn);
            let mut stack = Vec::new();
            match self.inner(module, &mut stack, 0) {
                Err(e) => {
                    for m in stack {
                        self.status[m] = Status::Evaluated;
                        self.error[m] = Some(e);
                    }
                    self.settle(module, Err(e));
                }
                Ok(_) if self.order[module].is_none() => self.settle(module, Ok(())),
                Ok(_) => {}
            }
        } else if let Some(state) = self.turns.iter().find(|(m, s)| *m == module && s.is_some()) {
            let state = state.1;
            self.turns[turn].1 = state;
        }
        while let Some(job) = self.jobs.pop_front() {
            match job {
                Job::Resume(m) => {
                    self.log.push_str(&m.to_string());
                    self.jobs.push_back(if self.g.throws[m] {
                        Job::Rejected(m, m)
                    } else {
                        Job::Fulfilled(m)
                    });
                }
                Job::Fulfilled(m) => self.fulfilled(m),
                Job::Rejected(m, e) => self.rejected(m, e),
            }
        }
        // The driver records each settled import once, in turn order of
        // settlement within this drain.
        let mut firsts: Vec<usize> = Vec::new();
        self.outcomes.clear();
        // The driver lists settled imports sorted by name.
        for (i, (_, state)) in self.turns.iter().enumerate() {
            match state {
                Some(Ok(())) => self.outcomes.push(format!("{i}ok")),
                Some(Err(e)) => {
                    if !firsts.contains(e) {
                        firsts.push(*e);
                    }
                    self.outcomes.push(format!("{i}e{e}"));
                }
                None => {}
            }
        }
        self.outcomes.sort();
    }
}

fn load(g: &Graph) -> Realm {
    let main = driver(g);
    let texts: Vec<String> = (0..g.deps.len()).map(|m| module_text(g, m)).collect();
    let graph = link("main.js", &main, &Default::default(), |_, name| {
        let name = name.strip_prefix("./")?;
        let text = match name {
            "main.js" => main.clone(),
            _ => texts[name
                .strip_prefix('m')?
                .strip_suffix(".js")?
                .parse::<usize>()
                .ok()?]
            .clone(),
        };
        Some(Source {
            name: name.into(),
            text,
        })
    })
    .unwrap();
    let artifact = compile_graph(&graph, &[]).unwrap();
    let mut realm = Realm::new(Limits::default(), SessionInputs::default());
    realm
        .load(Realm::verify_bytecode(&artifact.encode()).unwrap())
        .unwrap();
    realm
}

fn turn(realm: &mut Realm, i: usize) -> String {
    let started = realm.start_call(&format!("import{i}"), &[], &[], &Shape::Unit, &mut Local);
    assert!(
        matches!(started, CallOutcome::Settled(Ok(_))),
        "{started:?}"
    );
    match realm.start_call("log", &[], &[], &Shape::String, &mut Local) {
        CallOutcome::Settled(Ok(value)) => value.text().to_owned(),
        other => format!("{other:?}"),
    }
}

#[test]
fn seeded_generated_asynchronous_graphs_evaluate_as_the_specification_states() {
    let graphs = 300;
    let mut failures = Vec::new();
    let (mut waited, mut rejected, mut stuck) = (0, 0, 0);
    for seed in 0..graphs {
        let g = generate(seed);
        let n = g.deps.len();
        let mut model = Model {
            g: &g,
            status: vec![Status::New; n],
            error: vec![None; n],
            index: vec![0; n],
            ancestor: vec![0; n],
            order: vec![None; n],
            pending: vec![0; n],
            parents: vec![Vec::new(); n],
            root: (0..n).collect(),
            capability: vec![None; n],
            counter: 0,
            jobs: VecDeque::new(),
            log: String::new(),
            outcomes: Vec::new(),
            turns: Vec::new(),
        };
        let mut live = load(&g);
        for (i, &t) in g.targets.iter().enumerate() {
            model.import(i, t);
            let want = format!("{}|{}", model.log, model.outcomes.join(","));
            let snapshot = live.snapshot().unwrap();
            let image = Realm::encode_snapshot(&snapshot);
            let mut fork = Realm::fork(&snapshot).unwrap();
            drop(snapshot);
            let mut restored = Realm::from_checkpoint(&image, Limits::default())
                .unwrap_or_else(|e| panic!("seed {seed} turn {i}: {e:?}"));
            let got = turn(&mut live, i);
            let forked = turn(&mut fork, i);
            let resumed = turn(&mut restored, i);
            if got != want || forked != got || resumed != got {
                failures.push(format!(
                    "seed {seed} turn {i}: vm {got} model {want} fork {forked} restored {resumed}"
                ));
                break;
            }
        }
        waited += usize::from(g.waits.iter().any(|&w| w == Await::Once));
        rejected += usize::from(model.outcomes.iter().any(|o| o.contains('e')));
        stuck += usize::from(model.outcomes.len() < g.targets.len());
    }
    println!("{graphs} graphs: {waited} with a settling await, {rejected} with a rejection, {stuck} with an import that never settles");
    assert!(
        failures.is_empty(),
        "{} differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert!(
        waited >= 100 && rejected >= 40 && stuck >= 20,
        "too few graphs exercise the rules"
    );
}
