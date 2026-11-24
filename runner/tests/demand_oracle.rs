//! Compare accepted publications with a fresh evaluation of the same inputs
//! (LLP 1172.005 E16).

use exact_kernel::{Kernel, Offer, ViewId};
use exact_plan::{asm::Asm, ActionsRow, EventKind, Plan, Value};
use exact_runner::{
    instance::{Ids, SiteIndex, Tree, Update},
    vm::{self, Demand, Env, Outcome, Read, Trap},
    DataSource, Runner,
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
};

#[allow(dead_code)]
#[path = "../../semantics/difftest/src/gen/mod.rs"]
mod gen;
#[allow(dead_code)]
#[path = "../../semantics/difftest/src/observe.rs"]
mod observe;
#[allow(dead_code)]
#[path = "../../semantics/difftest/src/oracle.rs"]
mod oracle;
#[path = "../../semantics/difftest/src/rng.rs"]
mod rng;

// The replay driver and generator share this part of the differential script.
#[allow(dead_code)]
mod script {
    #[derive(Clone, Debug)]
    pub enum Event {
        Tap(String),
        Type(String, String),
        Clock(f64),
        TestClock(f64),
        Land,
        InputLand,
    }

    pub struct Case {
        pub name: String,
        pub seed: Option<u64>,
        pub source: String,
        pub events: Vec<Event>,
        pub path: Option<std::path::PathBuf>,
        pub stored: bool,
        pub prerendered: bool,
        pub launch: exact_runner::time::Launch,
    }

    impl Event {
        pub fn label(&self) -> String {
            format!("{self:?}")
        }
    }
}

use oracle::Oracle;
use script::{Case, Event};

fn seed_of(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |seed, byte| {
        (seed ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

enum Evaluation {
    Settled,
    Fresh,
    Substitute { row: u32, value: Value },
    NextInputs { slots: Vec<Value>, at_ms: f64 },
}

#[derive(Debug)]
struct DeriveRead {
    row: u32,
    scope: Vec<(Option<u32>, Option<Value>, Option<usize>)>,
    value: Result<(Value, bool), Trap>,
}

struct EvaluationReads {
    kind: Evaluation,
    reads: RefCell<Vec<DeriveRead>>,
    accepted_ms: f64,
    substituted: Cell<bool>,
}

impl EvaluationReads {
    fn new(kind: Evaluation, accepted_ms: f64) -> Self {
        Self {
            kind,
            reads: RefCell::default(),
            accepted_ms,
            substituted: Cell::new(false),
        }
    }
}

impl Demand for EvaluationReads {
    fn derive(&self, index: u32, env: &Env<'_>, pc: usize) -> Result<Outcome, Trap> {
        let row = &env.plan.derives[index as usize];
        let frames = env
            .plan
            .owner_frames(env.frames, row.owner, |frame| frame.region)
            .ok_or(Trap::BadScope { pc, depth: 0 })?;
        let (slots, now_ms) = match &self.kind {
            Evaluation::NextInputs { slots, at_ms } => (slots.as_slice(), *at_ms),
            _ => (env.slots, self.accepted_ms),
        };
        let nested = Env {
            frames,
            params: &[],
            slots,
            now_ms,
            ..*env
        };
        let evaluated = vm::eval(env.plan.code(row.body), &nested, &[]);
        let mut result = if matches!(self.kind, Evaluation::Fresh | Evaluation::NextInputs { .. })
            || row.unsettled
        {
            evaluated
        } else {
            let mut load = Asm::new();
            load.load_derive(exact_plan::DerivesId(index));
            vm::eval(
                &load.finish(),
                &Env {
                    demand: None,
                    ..nested
                },
                &[],
            )
        };
        let mut reads = self.reads.borrow_mut();
        if let Evaluation::Substitute { row, value } = &self.kind {
            if *row == index && !self.substituted.replace(true) {
                result.as_mut().expect("replace a successful read").value = value.clone();
            }
        }
        reads.push(DeriveRead {
            row: index,
            scope: frames
                .iter()
                .map(|frame| (frame.region, frame.key.as_deref().cloned(), frame.index))
                .collect(),
            value: result
                .as_ref()
                .map(|outcome| (outcome.value.clone(), outcome.store_dependent))
                .map_err(Clone::clone),
        });
        result
    }

    fn read(&self, _: Read, _: &Env<'_>) {}
}

fn layout(kernel: &mut Kernel, roots: &[ViewId]) {
    for root in roots {
        kernel
            .compute_layout(*root, Offer::definite(480.0, 640.0))
            .unwrap();
    }
}

#[derive(Debug, PartialEq)]
struct Node {
    site: Option<u32>,
    kind: exact_kernel::NodeType,
    depth: u16,
    hidden: bool,
    props: exact_kernel::PropList,
    style: exact_kernel::StyleProps,
    frame: exact_kernel::Frame,
    content: (f32, f32),
}

fn scene(kernel: &Kernel, site: impl Fn(ViewId) -> Option<u32>) -> Vec<Node> {
    kernel
        .rows(None)
        .unwrap()
        .into_iter()
        .map(|row| {
            let node = kernel.node(row.id).unwrap();
            Node {
                site: site(row.id),
                kind: row.node_type,
                depth: row.depth,
                hidden: kernel
                    .arena()
                    .flags(kernel.arena().slot_of(row.id).unwrap())
                    .has(exact_kernel::NodeFlags::HIDDEN),
                props: node.props.clone(),
                style: node.style.clone(),
                frame: node.frame,
                content: node.content,
            }
        })
        .collect()
}

fn rebuild(env: Env<'_>, kind: Evaluation) -> (Vec<Node>, Vec<DeriveRead>) {
    let sites = SiteIndex::new(env.plan);
    let mut ids = Ids::default();
    let evaluator = EvaluationReads::new(kind, env.now_ms);
    let mut update = Update::new(
        Env {
            demand: Some(&evaluator),
            ..env
        },
        &sites,
        &mut ids,
    );
    let tree = Tree::create(&mut update).unwrap();
    let mut kernel = Kernel::with_monospace();
    kernel.apply(0, 1, &update.ops).unwrap();
    layout(&mut kernel, &tree.roots());
    (
        scene(&kernel, |id| ids.site(id).map(|site| site.0)),
        evaluator.reads.into_inner(),
    )
}

fn compare_publication<D: DataSource>(
    runner: &mut Runner<D>,
    kind: Evaluation,
) -> Result<usize, String> {
    let roots = runner.roots();
    let root = roots[0];
    let ((settled_scene, settled), (fresh_scene, fresh)) = runner
        .read_at(root, |env| {
            (rebuild(*env, kind), rebuild(*env, Evaluation::Fresh))
        })
        .expect("root has an evaluation frame");
    let reads = compare_reads(&settled, &fresh)?;
    layout(runner.kernel_mut(), &roots);
    let displayed = scene(runner.kernel(), |id| {
        runner.site_of(id).map(|(site, _)| site.0)
    });
    if displayed != fresh_scene || settled_scene != fresh_scene {
        return Err(format!("displayed scene differs from scratch ({} displayed, {} fresh rows)\nfirst differing pair: {:?}",
            displayed.len(), fresh_scene.len(),
            displayed.iter().zip(&fresh_scene).find(|(a, b)| a != b)));
    }
    Ok(reads)
}

fn compare_reads(settled: &[DeriveRead], fresh: &[DeriveRead]) -> Result<usize, String> {
    for (i, (settled, fresh)) in settled.iter().zip(fresh).enumerate() {
        let values_equal = match (&settled.value, &fresh.value) {
            (Ok((a, a_store)), Ok((b, b_store))) => {
                a_store == b_store && exact_runner::compare::equivalent(a, b)
            }
            (Err(a), Err(b)) => a == b,
            _ => false,
        };
        if settled.row != fresh.row || settled.scope != fresh.scope || !values_equal {
            return Err(format!(
                "derive read {i}: reported {settled:?}, from scratch {fresh:?}"
            ));
        }
    }
    if settled.len() != fresh.len() {
        return Err(format!(
            "derive read count: reported {}, from scratch {}",
            settled.len(),
            fresh.len()
        ));
    }
    Ok(fresh.len())
}

fn compile(case: &Case) -> Result<Plan, String> {
    match &case.path {
        Some(path) => contract::compile_path_source(path, &case.source),
        None => contract::compile(&case.source),
    }
    .map_err(|error| error.to_string())
}

fn corpus(path: &str) -> Vec<Case> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../semantics/corpus")
        .join(path);
    let source = std::fs::read_to_string(&path).unwrap();
    let tests = contract::tests(&source).unwrap();
    let tests: serde_json::Value = serde_json::from_str(&contract::tests_json(&tests)).unwrap();
    tests
        .as_array()
        .unwrap()
        .iter()
        .map(|test| {
            let events = test["steps"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|step| {
                    let text = |field: &str| step[field].as_str().unwrap().to_owned();
                    match step["op"].as_str().unwrap() {
                        "tap" => {
                            assert_eq!(step["form"], "press");
                            assert!(step["modifiers"].is_null());
                            Some(Event::Tap(text("target")))
                        }
                        "type" => {
                            assert_eq!(step["append"], false);
                            Some(Event::Type(text("target"), text("text")))
                        }
                        "clock" => Some(Event::Clock(
                            text("arg").strip_prefix('+').unwrap().parse().unwrap(),
                        )),
                        op if op.starts_with("expect-") => None,
                        op => panic!("unsupported replay step {op} in {}", path.display()),
                    }
                })
                .collect();
            Case {
                name: format!(
                    "{}: {}",
                    path.file_name().unwrap().to_string_lossy(),
                    test["name"].as_str().unwrap()
                ),
                source: source.clone(),
                path: Some(path.clone()),
                events,
                seed: None,
                stored: false,
                prerendered: false,
                launch: Default::default(),
            }
        })
        .collect()
}

#[derive(Default)]
struct Counts {
    programs: usize,
    commits: usize,
    refusals: usize,
    boot_refusals: usize,
    cold_commits: usize,
    reads: usize,
}

// Execute a reader with the committed scopes, before the replay can advance
// them. The fresh leg recomputes just the loads the bytecode actually takes.
fn compare_reader(
    env: Env<'_>,
    accepted_ms: f64,
    kind: Evaluation,
    read: impl Fn(&Env<'_>) -> Result<Outcome, Trap>,
) -> Result<(Result<Outcome, Trap>, usize), String> {
    let settled = EvaluationReads::new(kind, accepted_ms);
    let fresh = EvaluationReads::new(Evaluation::Fresh, accepted_ms);
    let actual = read(&Env {
        demand: Some(&settled),
        ..env
    });
    let _ = read(&Env {
        demand: Some(&fresh),
        ..env
    });
    let reads = compare_reads(&settled.reads.borrow(), &fresh.reads.borrow())?;
    Ok((actual, reads))
}

fn mounted_reads(runner: &Runner<Oracle>, plan: &Plan, at: f64) -> usize {
    let mut reads = 0;
    for (view, site, _) in runner.sites_all() {
        if runner.kernel().node(view).is_none() {
            continue;
        }
        let count = runner
            .read_at(view, |env| {
                let node = plan.node(site);
                let bindings = node.bindings.iter().map(|b| plan.binding(b).expr);
                let mut count = 0;
                for code in bindings {
                    let (_, reads) = compare_reader(
                        Env { now_ms: at, ..*env },
                        at,
                        Evaluation::Settled,
                        |env| vm::eval(plan.code(code), env, &[]),
                    )
                    .unwrap_or_else(|error| panic!("site {}: {error}", site.0));
                    count += reads;
                }
                count
            })
            .expect("live site has a scope");
        reads += count;
    }
    reads
}

fn input_reads(runner: &Runner<Oracle>, plan: &Plan, accepted_ms: f64, event: &Event) -> usize {
    let (id, kinds) = match event {
        Event::Tap(id) => (id, &[EventKind::Press][..]),
        Event::Type(id, _) => (id, &[EventKind::Input, EventKind::Change][..]),
        _ => return 0,
    };
    let Some(view) = runner
        .kernel()
        .find_first_by_test_id(id)
        .and_then(|key| runner.kernel().node_by_key(key))
        .map(|node| node.id)
    else {
        return 0;
    };
    let (site, _) = runner.site_of(view).unwrap();
    let Some(handler) = kinds.iter().find_map(|kind| {
        plan.node(site)
            .handlers
            .iter()
            .map(|handler| plan.handler(handler))
            .find(|row| row.event == *kind)
    }) else {
        return 0;
    };
    let action = plan.action(handler.action);
    runner
        .read_at(view, |env| {
            let mut params = Vec::new();
            let mut reads = 0;
            for arg in handler.args.iter() {
                let code = plan.arg(arg).expr;
                let (outcome, count) =
                    compare_reader(*env, accepted_ms, Evaluation::Settled, |env| {
                        vm::eval(plan.code(code), env, &[])
                    })
                    .unwrap_or_else(|error| panic!("{id} argument: {error}"));
                reads += count;
                match outcome {
                    Ok(outcome) => params.push(outcome.value),
                    Err(_) => return reads,
                }
            }
            if let Event::Type(_, value) = event {
                params.push(Value::str(value));
            }
            if exact_runner::runner::check_action_arguments(plan, handler.action, &params).is_ok() {
                reads += action_reads(
                    Env {
                        params: &params,
                        ..*env
                    },
                    action,
                    accepted_ms,
                );
            }
            reads
        })
        .unwrap()
}

fn action_reads(env: Env<'_>, action: &ActionsRow, accepted_ms: f64) -> usize {
    let plan = env.plan;
    let allowed: Vec<_> = action
        .writes
        .iter()
        .map(|id| plan.write(id).slot.0)
        .collect();
    let (_, count) = compare_reader(env, accepted_ms, Evaluation::Settled, |env| {
        vm::eval(plan.code(action.body), env, &allowed)
    })
    .unwrap_or_else(|error| panic!("{} action: {error}", plan.str(action.name)));
    count
}

fn scenes_agree(actual: &mut Runner<Oracle>, full: &mut Runner<Oracle>) {
    let display = |runner: &mut Runner<Oracle>| {
        let roots = runner.roots();
        layout(runner.kernel_mut(), &roots);
        scene(runner.kernel(), |view| {
            runner.site_of(view).map(|(site, _)| site.0)
        })
    };
    let actual = display(actual);
    let fresh = display(full);
    assert!(
        actual == fresh,
        "{} displayed rows, {} full rows; first differing pair: {:?}",
        actual.len(),
        fresh.len(),
        actual.iter().zip(&fresh).find(|(a, b)| a != b)
    );
}

fn publication(
    actual: &mut Runner<Oracle>,
    full: &mut Runner<Oracle>,
    plan: &Plan,
    counts: &mut Counts,
    at: f64,
    cold: bool,
    label: &str,
) {
    counts.commits += 1;
    scenes_agree(actual, full);
    counts.reads += mounted_reads(actual, plan, at);
    if cold {
        counts.cold_commits += 1;
        counts.reads += compare_publication(actual, Evaluation::Settled)
            .unwrap_or_else(|error| panic!("{label}: {error}"));
    }
}

fn input(
    runner: &Runner<Oracle>,
    event: &Event,
) -> Option<(ViewId, exact_runner::Event, EventKind)> {
    let target = match event {
        Event::Tap(id) | Event::Type(id, _) => id,
        _ => return None,
    };
    let key = runner.kernel().find_first_by_test_id(target)?;
    let view = runner.kernel().node_by_key(key).unwrap().id;
    let (event, kind) = match event {
        Event::Tap(_) => (exact_runner::Event::Press, EventKind::Press),
        Event::Type(_, text) if runner.handlers_of(view).contains(&EventKind::Input) => (
            exact_runner::Event::Input(text.clone().into()),
            EventKind::Input,
        ),
        Event::Type(_, text) => (
            exact_runner::Event::Change(text.clone().into()),
            EventKind::Change,
        ),
        _ => unreachable!("input script event"),
    };
    Some((view, event, kind))
}

struct Replay<'a> {
    actual: Runner<Oracle>,
    full: Runner<Oracle>,
    plan: &'a Plan,
    counts: &'a mut Counts,
    accepted_ms: f64,
    cold: bool,
}

impl Replay<'_> {
    fn publication(&mut self, label: &str) {
        publication(
            &mut self.actual,
            &mut self.full,
            self.plan,
            self.counts,
            self.accepted_ms,
            self.cold,
            label,
        );
        assert_eq!(
            self.actual.carry().slots,
            self.full.carry().slots,
            "{label}: accepted slots"
        );
        let actual = self.actual.take_commands();
        let full = self.full.take_commands();
        assert_eq!(actual.len(), full.len(), "{label}: command count");
        for (actual, full) in actual.iter().zip(&full) {
            assert_eq!(
                (&actual.name, actual.source),
                (&full.name, full.source),
                "{label}: command identity"
            );
            assert!(
                exact_runner::compare::equivalent_all(&actual.args, &full.args),
                "{label}: command arguments {actual:?} differ from {full:?}"
            );
        }
        assert_eq!(
            self.actual.take_requests(),
            self.full.take_requests(),
            "{label}: requests"
        );
        assert_eq!(
            self.actual.data_ref().text(),
            self.full.data_ref().text(),
            "{label}: data answers"
        );
    }

    // The same host boundary as batch replay, with a publication visible
    // after each due callback instead of after the entire clock or input.
    fn due(&mut self, cutoff: f64, stop_on_refusal: bool, label: &str) {
        for step in 0..=exact_runner::TIMER_FIRE_LIMIT {
            let (b, actions) = self
                .full
                .trace_commits(|runner| runner.advance_one_timed(cutoff));
            let now_ms = b.receipts.first().map_or(b.now_ms, |receipt| receipt.at_ms);
            for action in actions.iter().filter_map(|line| {
                let action = line
                    .strip_prefix("ran task ")
                    .or_else(|| line.strip_prefix("ran then "))?;
                action.split_once(' ').map(|(name, _)| name)
            }) {
                let action = self
                    .plan
                    .actions
                    .iter()
                    .find(|row| self.plan.str(row.name) == action)
                    .expect("clock trace names a plan action");
                let root = self.actual.roots()[0];
                self.counts.reads += self
                    .actual
                    .read_at(root, |env| {
                        action_reads(
                            Env {
                                frames: &[],
                                now_ms,
                                ..*env
                            },
                            action,
                            self.accepted_ms,
                        )
                    })
                    .expect("root has an evaluation frame");
            }
            let (a, seen) = self
                .actual
                .trace_commits(|runner| runner.advance_one_timed(cutoff));
            assert_eq!(seen, actions, "{label}: clock action trace");
            assert_eq!(
                format!("{:?}", a.error),
                format!("{:?}", b.error),
                "{label}"
            );
            assert_eq!(a.receipts.len(), b.receipts.len(), "{label}");
            assert!(
                a.receipts.len() <= 1,
                "{label} returned multiple checkpoints"
            );
            if let Some(receipt) = a.receipts.first() {
                assert_eq!(receipt.at_ms, b.receipts[0].at_ms, "{label}");
                self.accepted_ms = receipt.at_ms;
                self.publication(label);
            }
            self.counts.refusals += usize::from(a.error.is_some());
            if a.error.is_some() && stop_on_refusal || a.error.is_none() && !a.needs_apply {
                return;
            }
            assert!(
                step < exact_runner::TIMER_FIRE_LIMIT,
                "{label} still has due work"
            );
        }
    }

    fn step(&mut self, event: &Event, label: &str) {
        if let Event::Clock(delta) = event {
            self.due(self.actual.now_ms() + delta, true, label);
            return;
        }
        let a = input(&self.actual, event);
        let b = input(&self.full, event);
        let (Some((view, event_a, kind)), Some((view_b, event_b, kind_b))) = (a, b) else {
            assert!(
                input(&self.actual, event).is_none() && input(&self.full, event).is_none(),
                "{label}"
            );
            self.counts.refusals += 1;
            return;
        };
        assert_eq!((view, kind), (view_b, kind_b), "{label}");
        if self.actual.handlers_of(view).contains(&kind) {
            self.due(self.actual.now_ms(), false, label);
            self.counts.reads += input_reads(&self.actual, self.plan, self.accepted_ms, event);
        }
        let a = self.actual.dispatch(view, event_a);
        let b = self.full.dispatch(view, event_b);
        assert_eq!(
            a.as_ref().err().map(|e| format!("{e:?}")),
            b.as_ref().err().map(|e| format!("{e:?}")),
            "{label}"
        );
        if a.is_ok() {
            self.accepted_ms = self.actual.now_ms();
            self.publication(label);
        } else {
            self.counts.refusals += 1;
        }
    }
}

fn replay(case: Case, counts: &mut Counts) {
    let plan = compile(&case).unwrap_or_else(|error| panic!("{}: {error}", case.name));
    let boot = || observe::boot(plan.clone(), Oracle::for_case(&plan, &case));
    counts.programs += 1;
    let (actual, mut full) = match (boot(), boot()) {
        (Ok(actual), Ok(full)) => (actual, full),
        (Err(actual), Err(full)) => {
            assert_eq!(
                format!("{actual:?}"),
                format!("{full:?}"),
                "{} boot",
                case.name
            );
            counts.boot_refusals += 1;
            return;
        }
        _ => panic!("{}: boot diverged", case.name),
    };
    full.set_full_evaluation(true);
    let cold =
        plan.slots.iter().all(|slot| slot.owner.is_none()) && actual.collections().is_empty();
    let accepted_ms = actual.now_ms();
    let mut replay = Replay {
        actual,
        full,
        plan: &plan,
        counts,
        accepted_ms,
        cold,
    };
    replay.publication(&case.name);
    for event in &case.events {
        replay.step(event, &format!("{} {event:?}", case.name));
    }
}

#[test]
fn corpus_publications_equal_from_scratch() {
    let paths = [
        "edge/body-reads-clock-derive.contract",
        "numbers/refuse-derive.contract",
        "resources/primitive.contract",
    ];
    let mut counts = Counts::default();
    for case in paths.into_iter().flat_map(corpus) {
        replay(case, &mut counts);
    }
    assert_eq!(counts.programs, 4);
    assert_eq!(counts.boot_refusals, 0);
    assert_eq!(counts.commits, 11);
    assert_eq!(counts.refusals, 3);
    assert!(counts.reads > 0);
    eprintln!(
        "{} corpus programs, {} scripts, {} commits, {} refusals, {} derive reads",
        paths.len(),
        counts.programs,
        counts.commits,
        counts.refusals,
        counts.reads
    );
}

#[test]
fn oracle_refuses_a_changed_read_value() {
    let case = corpus("numbers/refuse-derive.contract").remove(0);
    let plan = compile(&case).unwrap();
    let mut runner = observe::boot(plan.clone(), Oracle::for_case(&plan, &case)).unwrap();
    assert_eq!(compare_publication(&mut runner, Evaluation::Settled), Ok(1));
    let refusal = compare_publication(
        &mut runner,
        Evaluation::Substitute {
            row: 0,
            value: Value::Number(99.0),
        },
    )
    .unwrap_err();
    eprintln!("seed refused: {refusal}");
    assert!(refusal.starts_with("derive read 0:"));
    assert!(refusal.contains("Number(99.0)") && refusal.contains("Number(25.0)"));
}

#[test]
fn generated_publications_equal_from_scratch() {
    const PROGRAMS: u64 = 128;
    let mut counts = Counts::default();
    for seed in 7..7 + PROGRAMS {
        replay(gen::case(seed, &gen::Size::default()), &mut counts);
    }
    assert_eq!(counts.programs, PROGRAMS as usize);
    assert!(counts.programs - counts.boot_refusals >= 100);
    assert!(counts.commits > counts.programs);
    assert!(counts.reads >= counts.programs);
    eprintln!(
        "{} generated programs, {} boot refusals, {} commits ({} cold scene rebuilds), {} event refusals, {} derive reads",
        counts.programs, counts.boot_refusals, counts.commits, counts.cold_commits, counts.refusals, counts.reads
    );
}

fn boot_fixture(source: &str) -> (Plan, Runner<Oracle>) {
    let plan = contract::compile(source).unwrap();
    let runner = observe::boot(plan.clone(), Oracle::new(&plan, 1)).unwrap();
    (plan, runner)
}

fn text(runner: &Runner<Oracle>, id: &str) -> String {
    let key = runner.kernel().find_first_by_test_id(id).unwrap();
    runner
        .kernel()
        .node_by_key(key)
        .unwrap()
        .props
        .str(exact_kernel::PropId::Text)
        .unwrap()
        .to_owned()
}

#[test]
fn oracle_refuses_a_stale_dependency() {
    let (plan, mut runner) = boot_fixture(
        r#"component App
  state input = 0
  derive base = input + 1
  derive doubled = base * 2
  derive equal = base - base
  action edit
    input = input + 1
  view
    column
      text `${doubled}:${equal}` testId="shown"
      text `${base}` testId="shared"
"#,
    );
    compare_publication(&mut runner, Evaluation::Settled).unwrap();
    let base = plan
        .derives
        .iter()
        .position(|row| plan.str(row.name) == "base")
        .unwrap();
    let retained = runner.derive("base").unwrap().clone();
    assert_eq!(text(&runner, "shown"), "2:0");
    runner.act("edit", vec![]).unwrap();
    assert_eq!(text(&runner, "shown"), "4:0");
    assert_eq!(text(&runner, "shared"), "2");
    compare_publication(&mut runner, Evaluation::Settled).unwrap();

    let error = compare_publication(
        &mut runner,
        Evaluation::Substitute {
            row: base as u32,
            value: retained,
        },
    )
    .unwrap_err();
    eprintln!("stale dependency refused: {error}");
    assert!(error.starts_with("derive read "));
    assert!(error.contains("Number(1.0)") && error.contains("Number(2.0)"));
}

#[test]
fn oracle_refuses_reads_of_the_next_turns_inputs() {
    let (plan, mut runner) = boot_fixture(
        r#"component App
  state input = 2
  state seen = 0
  derive sample = input + performanceNow()
  action edit(value: number)
    seen = sample
    input = value
  view
    column
      text `${seen}:${sample}` testId="shown"
"#,
    );
    let action = plan
        .actions
        .iter()
        .find(|row| plan.str(row.name) == "edit")
        .unwrap();
    let allowed: Vec<_> = action
        .writes
        .iter()
        .map(|id| plan.write(id).slot.0)
        .collect();
    let root = runner.roots()[0];
    let mut accepted_ms = runner.now_ms();
    let mut previous = 2.0;
    let scheduled = [(10.0, 3.0, "2:13"), (20.0, 4.0, "13:24")];
    for (turn, &(at, input, expected)) in scheduled.iter().enumerate() {
        let advance = runner.advance_timed(at);
        assert!(advance.receipts.is_empty() && advance.error.is_none());
        runner
            .read_at(root, |env| {
                let params = [Value::Number(input)];
                let env = Env {
                    params: &params,
                    ..*env
                };
                let read = |env: &Env<'_>| vm::eval(plan.code(action.body), env, &allowed);
                let (outcome, reads) =
                    compare_reader(env, accepted_ms, Evaluation::Settled, read).unwrap();
                assert_eq!(reads, 1);
                assert_eq!(outcome.unwrap().writes[0].1, Value::Number(previous));

                if let Some(&(next_at, next_input, _)) = scheduled.get(turn + 1) {
                    let mut slots = env.slots.to_vec();
                    let index = plan
                        .slots
                        .iter()
                        .position(|row| plan.str(row.name) == "input")
                        .unwrap();
                    slots[index] = Value::Number(next_input);
                    let error = compare_reader(
                        env,
                        accepted_ms,
                        Evaluation::NextInputs {
                            slots,
                            at_ms: next_at,
                        },
                        read,
                    )
                    .unwrap_err();
                    eprintln!("next-turn inputs refused: {error}");
                    assert!(error.starts_with("derive read 0:"));
                    assert!(error.contains("Number(2.0)") && error.contains("Number(24.0)"));
                }
            })
            .unwrap();
        runner.act("edit", vec![Value::Number(input)]).unwrap();
        assert_eq!(text(&runner, "shown"), expected);
        compare_publication(&mut runner, Evaluation::Settled).unwrap();
        accepted_ms = at;
        previous = at + input;
    }
}

#[derive(Debug, Clone, PartialEq)]
struct CacheEntry {
    reads: Vec<String>,
    value: Value,
}

fn pick_entry(env: Env<'_>) -> CacheEntry {
    let plan = env.plan;
    let pick = plan
        .derives
        .iter()
        .find(|row| plan.str(row.name) == "pick")
        .unwrap();
    let observer = EvaluationReads::new(Evaluation::Fresh, env.now_ms);
    let outcome = vm::eval(
        plan.code(pick.body),
        &Env {
            demand: Some(&observer),
            ..env
        },
        &[],
    )
    .unwrap();
    let reads = outcome
        .reads
        .into_iter()
        .map(|(op, index)| {
            assert_eq!(op, exact_plan::Opcode::LoadSlot);
            plan.str(plan.slots[index as usize].name).to_owned()
        })
        .collect();
    CacheEntry {
        reads,
        value: outcome.value,
    }
}

fn check_discarded_entry(before: &CacheEntry, after: &CacheEntry) -> Result<(), String> {
    if after != before {
        return Err(format!(
            "accepted cache changed: {before:?} to {after:?}; following read {:?}",
            after.value
        ));
    }
    Ok(())
}

// The runner has no turn-local derive cache yet. The same observation will
// check the real entry and its executed dependencies when they are exposed.
#[test]
fn oracle_refuses_a_candidate_entry_kept_after_refusal_or_abort() {
    let (plan, mut runner) = boot_fixture(
        r#"component App
  state useNew = false
  state oldValue = 2
  state newValue = 4
  state divisor = 1
  derive pick = useNew ? newValue : oldValue
  action refused
    useNew = true
    divisor = 0
  action following
    oldValue = oldValue + 1
  view
    column
      text `${pick}` testId="shown"
      for i in range(1 / divisor) key=i
        text `${i}`
"#,
    );
    let (before, staged) = runner
        .read_at(runner.roots()[0], |env| {
            let mut slots = env.slots.to_vec();
            let guard = plan
                .slots
                .iter()
                .position(|slot| plan.str(slot.name) == "useNew")
                .unwrap();
            slots[guard] = Value::Bool(true);
            (
                pick_entry(*env),
                pick_entry(Env {
                    slots: &slots,
                    ..*env
                }),
            )
        })
        .unwrap();
    assert_eq!(before.reads, ["useNew", "oldValue"]);
    assert_eq!(before.value, Value::Number(2.0));
    assert_eq!(staged.reads, ["useNew", "newValue"]);
    assert_eq!(staged.value, Value::Number(4.0));
    for refused in [true, false] {
        let epoch = runner.kernel().epoch();
        let mut accepted = before.clone();
        let proposed = staged.clone();
        assert_ne!(accepted, proposed);
        if refused {
            let failure = runner.act("refused", vec![]).unwrap_err();
            assert!(format!("{failure:?}").contains("RangeCount"), "{failure:?}");
            assert_eq!(runner.slot("useNew"), Some(&Value::Bool(false)));
        }
        // The candidate never installs when the operation is dropped.
        assert_eq!(runner.kernel().epoch(), epoch);
        assert_eq!(text(&runner, "shown"), "2");
        assert_eq!(check_discarded_entry(&before, &accepted), Ok(()));

        accepted = proposed;
        let failure = check_discarded_entry(&before, &accepted).unwrap_err();
        eprintln!("leaked entry refused: {failure}");
        assert!(failure.contains("following read Number(4.0)"));
        assert!(failure.contains("oldValue") && failure.contains("newValue"));
    }
    runner.act("following", vec![]).unwrap();
    assert_eq!(text(&runner, "shown"), "3");
}

#[test]
fn oracle_refuses_evaluating_an_unread_trap() {
    let (plan, runner) = boot_fixture(
        r#"component App
  state divisor = 1
  state show = true
  derive risky = range(1 / divisor).length
  view
    column
      text `${divisor}` testId="shown"
      if show
        text `${risky}` testId="risky"
"#,
    );
    assert_eq!(text(&runner, "risky"), "1");
    // Model the proposal that hides the only reader in the same turn.
    runner
        .read_at(runner.roots()[0], |env| {
            let mut slots = env.slots.to_vec();
            for (index, row) in plan.slots.iter().enumerate() {
                match plan.str(row.name) {
                    "divisor" => slots[index] = Value::Number(0.0),
                    "show" => slots[index] = Value::Bool(false),
                    _ => {}
                }
            }
            let proposed = Env {
                slots: &slots,
                ..*env
            };
            let (scene, reads) = rebuild(proposed, Evaluation::Fresh);
            assert!(reads.is_empty());
            assert_eq!(scene.len(), 2);
            assert_eq!(scene[1].props.str(exact_kernel::PropId::Text), Some("0"));
            let row = plan
                .derives
                .iter()
                .position(|row| plan.str(row.name) == "risky")
                .unwrap();
            let evaluator = EvaluationReads::new(Evaluation::Fresh, env.now_ms);
            // The eager mutant runs the body before rebuilding the mounted scene.
            let trapped = evaluator.derive(
                row as u32,
                &Env {
                    demand: Some(&evaluator),
                    ..proposed
                },
                0,
            );
            assert!(
                matches!(trapped, Err(Trap::RangeCount { .. })),
                "{trapped:?}"
            );
            let failure = compare_reads(&evaluator.reads.into_inner(), &reads).unwrap_err();
            eprintln!("unread evaluation refused: {failure} ({trapped:?})");
            assert_eq!(failure, "derive read count: reported 1, from scratch 0");
        })
        .unwrap();
}

#[test]
fn a_live_clock_turn_publishes_the_scene_and_queries_once() {
    let (_, mut runner) = boot_fixture(
        r#"component App
  state input = 1
  derive shown = input + 1
  resource reply = answer(input) as shape number
  action edit
    input = input + 1
  view
    column
      text `${shown}` testId="shown"
      text `${reply}`
"#,
    );
    let start = std::time::Instant::now();
    runner.set_live_clock(Some(Box::new(move || {
        start.elapsed().as_secs_f64() * 1_000.0
    })));
    let before = runner.data_ref().transcript.borrow().len();
    assert_eq!(before, 1);
    let epoch = runner.kernel().epoch();
    runner.act("edit", vec![]).unwrap();
    assert_eq!(runner.kernel().epoch(), epoch + 1);
    assert_eq!(text(&runner, "shown"), "3");
    assert_eq!(runner.data_ref().transcript.borrow().len(), before + 1);
    compare_publication(&mut runner, Evaluation::Settled).unwrap();
}
