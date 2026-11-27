//! Module evaluation against a test-only model of cyclic module records as
//! ECMA-262 §16.2.1.5 states them for synchronous graphs: Link refuses a
//! graph with a missing export before any body runs, InnerModuleEvaluation
//! walks dependencies depth first in request order, a strongly connected
//! component completes when its root returns, and an abrupt completion is
//! cached on every module on the stack. Generated graphs of two to eight
//! modules (static cycles, a throw at a chosen module, a missing export,
//! literal dynamic imports, a namespace read before its binding is
//! initialised by member access, `Object.keys`, `Reflect.ownKeys` and `in`)
//! run through the VM, one dynamic import per turn, with a fork and a
//! restored checkpoint beside the live realm at every turn; the observable
//! log (evaluation order, namespace reads, each import's outcome and error
//! identity) equals the model's, and the fork and the restored realm answer
//! as the live one does.
use exact_js_compile::compile_graph;
use exact_js_syntax::modules::{link, Source};
use exact_js_vm::Realm;
use exact_js_vm_api::*;

struct Local;
impl Host for Local {
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
        panic!("unexpected host post");
    }
    fn call_sync(&mut self, _: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        panic!("unexpected synchronous host call");
    }
}

struct Graph {
    deps: Vec<Vec<usize>>,
    throws: Vec<bool>,
    missing: Vec<bool>,
    /// Whether the module reads its first dependency's namespace in its body.
    reads: Vec<bool>,
    targets: Vec<usize>,
}

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn below(&mut self, n: u64) -> usize {
        (self.next() % n) as usize
    }
}

fn generate(seed: u64) -> Graph {
    let mut r = Lcg(seed);
    let n = 2 + r.below(7);
    let deps = (0..n)
        .map(|m| {
            (0..n)
                .filter(|&d| d != m && r.below(10) < 3)
                .collect::<Vec<_>>()
        })
        .collect();
    let throws = (0..n).map(|_| r.below(4) == 0).collect();
    let missing = (0..n).map(|_| r.below(7) == 0).collect();
    let reads = (0..n).map(|_| r.below(3) == 0).collect();
    let targets = (0..1 + r.below(4)).map(|_| r.below(n as u64)).collect();
    Graph {
        deps,
        throws,
        missing,
        reads,
        targets,
    }
}

/// The module's text: its static imports in request order, a log entry, and
/// an optional throw. A module with a missing export imports a name its
/// first dependency (or the shared helper) does not export.
fn module_text(g: &Graph, m: usize) -> String {
    let mut text = String::new();
    for d in &g.deps[m] {
        text.push_str(&format!("import './m{d}.js';\n"));
    }
    if g.missing[m] {
        text.push_str("import {absent} from './helper.js';\n");
    }
    let read = g.reads[m].then(|| g.deps[m].first()).flatten();
    if let Some(k) = read {
        text.push_str(&format!("import * as ns from './m{k}.js';\n"));
    }
    text.push_str(&format!("(globalThis.log ??= []).push('{m}');\n"));
    if let Some(k) = read {
        // Member access and enumerable keys read the binding; own keys and
        // `in` read only the export names.
        text.push_str(&format!(
            "{{ const probe = f => {{ try {{ f(); return 'o'; }} catch (e) {{ return e instanceof ReferenceError ? 'r' : 'x'; }} }};
               globalThis.log.push('({k}' + probe(() => ns.v) + probe(() => Object.keys(ns)) + Reflect.ownKeys(ns).length + ('v' in ns) + ')'); }}\n"
        ));
    }
    if g.throws[m] {
        text.push_str(&format!("throw new Error('e{m}');\n"));
    }
    text.push_str(&format!("export let v = {m};\n"));
    text
}

fn driver(g: &Graph) -> String {
    let mut text = String::from(
        "const firsts = {};
         function describe(e) {
             if (e instanceof SyntaxError) return 'link';
             const same = (firsts[e.message] ??= e) === e;
             return e.message + (same ? '' : '!');
         }
         export function log() { return (globalThis.log ?? []).join(''); }\n",
    );
    for (i, t) in g.targets.iter().enumerate() {
        text.push_str(&format!(
            "export function import{i}() {{ return import('./m{t}.js').then(() => 'ok', describe); }}\n"
        ));
    }
    text
}

#[derive(Clone, Copy, PartialEq)]
enum Status {
    New,
    Evaluating,
    Evaluated,
}

/// The specification's synchronous Link and Evaluate over the graph.
struct Model<'g> {
    g: &'g Graph,
    status: Vec<Status>,
    error: Vec<Option<usize>>,
    index: Vec<usize>,
    ancestor: Vec<usize>,
    initialized: Vec<bool>,
    log: String,
}

impl Model<'_> {
    fn link_fails(&self, target: usize) -> bool {
        let mut seen = vec![false; self.g.deps.len()];
        let mut stack = vec![target];
        while let Some(m) = stack.pop() {
            if std::mem::replace(&mut seen[m], true) {
                continue;
            }
            if self.g.missing[m] && self.status[m] == Status::New {
                return true;
            }
            stack.extend(&self.g.deps[m]);
        }
        false
    }

    /// ECMA-262 §16.2.1.5.3.1 InnerModuleEvaluation; `Err` carries the
    /// module whose error is thrown.
    fn inner(&mut self, m: usize, stack: &mut Vec<usize>, mut next: usize) -> Result<usize, usize> {
        match self.status[m] {
            Status::Evaluated => return self.error[m].map_or(Ok(next), Err),
            Status::Evaluating => return Ok(next),
            Status::New => {}
        }
        self.status[m] = Status::Evaluating;
        self.index[m] = next;
        self.ancestor[m] = next;
        next += 1;
        stack.push(m);
        for &d in &self.g.deps[m].clone() {
            next = self.inner(d, stack, next)?;
            if self.status[d] == Status::Evaluating {
                self.ancestor[m] = self.ancestor[m].min(self.ancestor[d]);
            }
        }
        self.log.push_str(&m.to_string());
        if let Some(&k) = self.g.reads[m].then(|| self.g.deps[m].first()).flatten() {
            let read = if self.initialized[k] { 'o' } else { 'r' };
            self.log.push_str(&format!("({k}{read}{read}2true)"));
        }
        if self.g.throws[m] {
            return Err(m);
        }
        self.initialized[m] = true;
        if self.ancestor[m] == self.index[m] {
            while let Some(done) = stack.pop() {
                self.status[done] = Status::Evaluated;
                if done == m {
                    break;
                }
            }
        }
        Ok(next)
    }

    fn import(&mut self, target: usize, firsts: &mut Vec<usize>) -> String {
        if self.link_fails(target) {
            return "link".into();
        }
        let mut stack = Vec::new();
        match self.inner(target, &mut stack, 0) {
            Ok(_) => "ok".into(),
            Err(thrower) => {
                for m in stack {
                    self.status[m] = Status::Evaluated;
                    self.error[m] = Some(thrower);
                }
                // The same error object every time: the driver marks a
                // different object with the same message.
                if !firsts.contains(&thrower) {
                    firsts.push(thrower);
                }
                format!("e{thrower}")
            }
        }
    }
}

fn load(g: &Graph) -> Result<Realm, String> {
    let main = driver(g);
    let n = g.deps.len();
    let texts: Vec<String> = (0..n).map(|m| module_text(g, m)).collect();
    let graph = link("main.js", &main, &Default::default(), |_, name| {
        let name = name.strip_prefix("./")?;
        let text = match name {
            "main.js" => main.clone(),
            "helper.js" => "export const present = 1;".into(),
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
    .map_err(|e| format!("{e:?}"))?;
    let artifact = compile_graph(&graph, &[]).map_err(|e| format!("{e:?}"))?;
    let mut realm = Realm::new(Limits::default(), SessionInputs::default());
    realm
        .load(Realm::verify_bytecode(&artifact.encode()).map_err(|e| format!("{e:?}"))?)
        .map_err(|e| format!("{e:?}"))?;
    Ok(realm)
}

fn text(realm: &mut Realm, export: &str) -> String {
    match realm.start_call(export, &[], &[], &Shape::String, &mut Local) {
        CallOutcome::Settled(Ok(value)) => value.text().to_owned(),
        other => format!("{other:?}"),
    }
}

#[test]
fn seeded_generated_graphs_evaluate_as_the_specification_states() {
    let (mut cyclic, mut thrown, mut linked, mut cached, mut early) = (0, 0, 0, 0, 0);
    let mut failures = Vec::new();
    let graphs = 300;
    for seed in 0..graphs {
        let g = generate(seed);
        let n = g.deps.len();
        let mut model = Model {
            g: &g,
            status: vec![Status::New; n],
            error: vec![None; n],
            index: vec![0; n],
            ancestor: vec![0; n],
            initialized: vec![false; n],
            log: String::new(),
        };
        let mut firsts = Vec::new();
        let mut want: Vec<String> = Vec::new();
        for &t in &g.targets {
            let outcome = model.import(t, &mut firsts);
            want.push(format!("{outcome}|{}", model.log));
        }
        let mut live = load(&g).unwrap_or_else(|e| panic!("seed {seed} does not compile: {e}"));
        let mut got = Vec::new();
        for i in 0..g.targets.len() {
            // Each turn runs on a realm restored from the previous turn's
            // image, and the live realm answers the same.
            let snapshot = live.snapshot().unwrap();
            let image = Realm::encode_snapshot(&snapshot);
            let mut fork = Realm::fork(&snapshot).unwrap();
            drop(snapshot);
            let mut restored = Realm::from_checkpoint(&image, Limits::default()).unwrap();
            let kept = format!(
                "{}|{}",
                text(&mut live, &format!("import{i}")),
                text(&mut live, "log")
            );
            let resumed = format!(
                "{}|{}",
                text(&mut restored, &format!("import{i}")),
                text(&mut restored, "log")
            );
            let forked = format!(
                "{}|{}",
                text(&mut fork, &format!("import{i}")),
                text(&mut fork, "log")
            );
            if kept != resumed || kept != forked {
                failures.push(format!(
                    "seed {seed} turn {i}: live {kept} restored {resumed} forked {forked}"
                ));
            }
            got.push(kept);
        }
        if got != want {
            failures.push(format!("seed {seed}: vm {got:?} model {want:?}"));
        }
        let has_cycle = (0..n).any(|m| g.deps[m].iter().any(|&d| g.deps[d].contains(&m)))
            || (0..n).any(|m| reaches(&g, m, m));
        cyclic += usize::from(has_cycle);
        thrown += usize::from(want.iter().any(|w| w.starts_with('e')));
        linked += usize::from(want.iter().any(|w| w.starts_with("link")));
        cached +=
            usize::from(want.len() > 1 && want.iter().filter(|w| w.starts_with('e')).count() > 1);
        early += usize::from(want.iter().any(|w| w.contains("rr2true")));
    }
    println!("{graphs} graphs: {cyclic} cyclic, {thrown} with a throw, {linked} with a link error, {cached} with a cached error, {early} with a namespace read before initialization");
    assert!(
        failures.is_empty(),
        "{} differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert!(
        cyclic >= 60 && thrown >= 60 && linked >= 30 && cached >= 20 && early >= 20,
        "too few graphs exercise the rules"
    );
}

fn reaches(g: &Graph, from: usize, to: usize) -> bool {
    let mut seen = vec![false; g.deps.len()];
    let mut stack = g.deps[from].clone();
    while let Some(m) = stack.pop() {
        if m == to {
            return true;
        }
        if !std::mem::replace(&mut seen[m], true) {
            stack.extend(&g.deps[m]);
        }
    }
    false
}
