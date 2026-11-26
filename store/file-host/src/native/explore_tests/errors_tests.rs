//! The error explorer: each file or directory operation of a short history through the
//! public API fails in turn; the history goes on, reopens in the same process, and is
//! then cut through the cut model and opened again.
use super::*;
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy, Debug)]
enum Step {
    Create,
    Commit(u8, Durability, usize),
    /// Maintenance until nothing is owed.
    Maintain,
    Close,
    Open(Epoch),
    Destroy,
    /// The free space the live volume reports, in units, or the volume's own.
    Free(Option<u64>),
}
use Durability::{Relaxed, Strict};
use Step::*;

struct History {
    name: &'static str,
    options: Options,
    steps: Vec<Step>,
}
fn maintained() -> Options {
    Options {
        freeze_bytes: 1,
        slice_bytes: 4096,
        ..Default::default()
    }
}
/// Smallest first: a group's reproduction is taken from the first history that shows it.
fn histories() -> Vec<History> {
    let h = |name, options, steps| History {
        name,
        options,
        steps,
    };
    let d = Options::default;
    vec![
        h("create", d(), vec![Create, Commit(1, Strict, 20), Close]),
        h(
            "reopen-same",
            d(),
            vec![
                Create,
                Commit(1, Strict, 20),
                Close,
                Open(1),
                Commit(2, Strict, 20),
                Close,
            ],
        ),
        h(
            "reopen-higher",
            d(),
            vec![
                Create,
                Commit(1, Strict, 20),
                Close,
                Open(2),
                Commit(2, Strict, 20),
                Close,
            ],
        ),
        h(
            "relaxed-strict",
            d(),
            vec![
                Create,
                Commit(1, Relaxed, 20),
                Commit(2, Strict, 20),
                Commit(3, Relaxed, 20),
                Close,
            ],
        ),
        h(
            "large",
            d(),
            vec![
                Create,
                Commit(1, Strict, 80_000),
                Commit(2, Strict, 20),
                Close,
            ],
        ),
        h(
            "edge",
            d(),
            vec![
                Create,
                Commit(1, Strict, 20),
                Free(Some(2)),
                Commit(2, Strict, 20),
                Free(Some(1)),
                Commit(3, Strict, 20),
                Free(None),
                Close,
            ],
        ),
        h(
            "maintain",
            maintained(),
            vec![
                Create,
                Commit(1, Strict, 20),
                Maintain,
                Commit(2, Relaxed, 20),
                Commit(3, Strict, 20),
                Maintain,
                Close,
            ],
        ),
        h(
            "destroy",
            d(),
            vec![
                Create,
                Commit(1, Strict, 20),
                Close,
                Destroy,
                Open(1),
                Commit(2, Strict, 20),
                Close,
            ],
        ),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Full,
    Io,
    /// A sync that fails once and drops its pages; later syncs report success.
    Lost,
}
impl Kind {
    fn error(self) -> io::ErrorKind {
        match self {
            Kind::Full => io::ErrorKind::StorageFull,
            _ => io::ErrorKind::Other,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Kind::Full => "full",
            Kind::Io => "io",
            Kind::Lost => "lost-sync",
        }
    }
}

fn call(step: Step) -> &'static str {
    match step {
        Create => "create",
        Commit(_, Strict, _) => "strict-commit",
        Commit(_, Relaxed, _) => "relaxed-commit",
        Maintain => "maintain",
        Close => "close",
        Open(_) => "open",
        Destroy => "destroy",
        Free(_) => "free",
    }
}
fn definite(e: &Refusal) -> bool {
    matches!(e, Refusal::Full | Refusal::Busy | Refusal::BatchOutOfBounds)
}

/// One operation to fail: its index among all the history's operations, and how.
#[derive(Clone, Copy)]
struct Fault {
    at: usize,
    kind: Kind,
}

/// The fault-free run's operations: (step, class, nth of that class in the step).
struct Plan {
    ops: Vec<(usize, String, usize)>,
    /// Bytes under the partition after each step.
    bytes: Vec<u64>,
}

fn tree_bytes(root: &Path) -> u64 {
    Tree::take(root)
        .files
        .iter()
        .map(|f| f.2.len() as u64)
        .sum()
}

/// The published state a later open reads: the selector, the slots, logs, manifests, runs.
fn published(root: &Path) -> BTreeMap<String, Vec<u8>> {
    Tree::take(root)
        .image()
        .into_iter()
        .filter(|(name, _)| {
            let leaf = name.rsplit('/').next().unwrap();
            name == "selector"
                || leaf == "0"
                || (leaf.starts_with(['l', 'm', 'r']) && !leaf.ends_with(".stage"))
        })
        .collect()
}
/// What a refused open changed of the published state; a name it left beside it is debris.
fn changed(
    before: &BTreeMap<String, Vec<u8>>,
    after: &BTreeMap<String, Vec<u8>>,
) -> BTreeSet<String> {
    before
        .iter()
        .filter(|(k, v)| after.get(*k) != Some(*v))
        .map(|(k, _)| k.clone())
        .collect()
}

/// What each decoder made of an image, by the image's digest, shared by a history's runs.
type Cache =
    Rc<std::cell::RefCell<BTreeMap<u64, (Result<(Rows, u64), String>, Result<Rows, String>)>>>;

/// A defect seeded in a double of the host at the driver's boundary.
#[derive(Clone, Copy, PartialEq)]
enum Seed {
    /// A refused open writes a head slot.
    HeadAfterRefusedOpen,
    /// A strict commit answers `Full` after its row is durable.
    FullAfterDurable,
}

struct Run<'a> {
    history: &'a History,
    fault: Option<Fault>,
    seed: Option<Seed>,
    root: tempfile::TempDir,
    host: NativeDirectory,
    handle: Option<Handle>,
    epoch: Epoch,
    created: bool,
    /// Rows a strict acknowledgement covers.
    promised: BTreeMap<Vec<u8>, Vec<u8>>,
    refused: BTreeSet<Vec<u8>>,
    submitted: BTreeMap<Vec<u8>, Vec<u8>>,
    /// The failure the handle answered, after which it must answer only failures.
    failed: Option<Refusal>,
    violations: Vec<(&'static str, String)>,
    fired: Rc<Cell<Option<usize>>>,
    cache: Cache,
    /// The writer opens one cut image in this many; the reader reads every one.
    writer_every: u64,
    /// The step during which the fault fired.
    failed_step: Option<usize>,
    bytes: Vec<u64>,
}

impl<'a> Run<'a> {
    fn new(history: &'a History, fault: Option<Fault>, cache: &Cache) -> Self {
        let root = tempfile::tempdir().unwrap();
        let host = NativeDirectory::new(PARTITION, history.options);
        let fired = Rc::new(Cell::new(None));
        if let Some(f) = fault {
            let (seen, mut i) = (fired.clone(), 0);
            *host.fault.borrow_mut() = Some(Box::new(move |_op| {
                i += 1;
                (i == f.at + 1).then(|| {
                    seen.set(Some(f.at));
                    f.kind.error()
                })
            }));
        }
        Self {
            history,
            fault,
            seed: None,
            root,
            host,
            handle: None,
            epoch: 1,
            created: false,
            promised: BTreeMap::new(),
            refused: BTreeSet::new(),
            submitted: BTreeMap::new(),
            failed: None,
            violations: Vec::new(),
            fired,
            cache: cache.clone(),
            writer_every: 1,
            failed_step: None,
            bytes: Vec::new(),
        }
    }
    fn path(&self) -> &Path {
        self.root.path()
    }
    fn violation(&mut self, law: &'static str, detail: String) {
        self.violations.push((law, detail));
    }
    /// Whether this step is the one during which the fault fired.
    fn during(&mut self, i: usize) -> bool {
        if self.failed_step.is_none() && self.fired.get().is_some() {
            self.failed_step = Some(i);
            return true;
        }
        false
    }
    fn answered(&mut self, i: usize, step: Step, answer: &Result<(), Refusal>, mutating: bool) {
        let during = self.during(i);
        if during && answer.is_ok() {
            self.violation(
                "failure-answered-success",
                format!("step {i} {} answered Ok", call(step)),
            );
        }
        if mutating {
            if let Some(first) = &self.failed {
                let same = matches!(answer, Err(e) if std::mem::discriminant(e) == std::mem::discriminant(first));
                if !same {
                    let first = first.clone();
                    self.violation(
                        "answer-after-failure",
                        format!(
                            "step {i} {} answered {answer:?} after {first:?}",
                            call(step)
                        ),
                    );
                }
            } else if let Err(e) = answer {
                if during || !definite(e) {
                    self.failed = Some(e.clone());
                }
            }
        }
    }
    fn strict_covers(&mut self) {
        if let Some(h) = &self.handle {
            if let Ok(rows) = all_rows(h) {
                self.promised.extend(rows);
            }
        }
    }
    fn step(&mut self, i: usize, step: Step) {
        match step {
            Create => {
                let answer = self.host.create(self.path(), 11, 1).map(|h| {
                    self.handle = Some(h);
                });
                self.answered(i, step, &answer, false);
                // A creation that failed resumes when tried again in the same process.
                if let Err(e) = answer {
                    // Creation that published its selector is opened, not created again.
                    let again = self.host.create(self.path(), 11, 1).or_else(|e| match e {
                        Refusal::CannotRecover(_) => self.host.open(self.path(), 1),
                        e => Err(e),
                    });
                    match again {
                        Ok(h) => self.handle = Some(h),
                        Err(again) => {
                            self.violation(
                                "create-retry-refused",
                                format!("step {i}: {e:?}, then {again:?}"),
                            );
                            return;
                        }
                    }
                }
                self.created = true;
            }
            Commit(key, mode, size) => {
                let Some(h) = &mut self.handle else { return };
                let batch = put(&[key], size);
                self.submitted.insert(vec![key], value(&[key], size));
                let mut answer = h.commit(&batch, mode);
                if self.seed == Some(Seed::FullAfterDurable) && answer.is_ok() && mode == Strict {
                    answer = Err(Refusal::Full);
                }
                if let Err(e) = &answer {
                    if definite(e) {
                        self.refused.insert(vec![key]);
                        if h.get(&[key]).ok().flatten().is_some() {
                            self.violation(
                                "refusal-applied",
                                format!("step {i}: {e:?}, yet the row is read at once"),
                            );
                        }
                    }
                } else if mode == Strict {
                    self.strict_covers();
                }
                self.answered(i, step, &answer, true);
            }
            Maintain => {
                let Some(h) = &mut self.handle else { return };
                let mut answer = Ok(());
                for _ in 0..200 {
                    match h.maintain() {
                        Ok(true) => continue,
                        Ok(false) => break,
                        Err(e) => {
                            answer = Err(e);
                            break;
                        }
                    }
                }
                self.answered(i, step, &answer, true);
            }
            Close => {
                let Some(h) = self.handle.take() else { return };
                let answer = self.host.close(h);
                let during = self.during(i);
                if during && answer.is_ok() {
                    self.violation(
                        "failure-answered-success",
                        format!("step {i} close answered Ok"),
                    );
                }
                if let (Some(first), Ok(())) = (&self.failed, &answer) {
                    let first = first.clone();
                    self.violation(
                        "answer-after-failure",
                        format!("step {i} close answered Ok after {first:?}"),
                    );
                }
                self.failed = None;
            }
            Open(epoch) => {
                self.handle = None;
                self.failed = None;
                self.epoch = epoch;
                let before = published(self.path());
                let answer = self.host.open(self.path(), epoch).map(|h| {
                    self.handle = Some(h);
                });
                let during = self.during(i);
                if during && answer.is_ok() {
                    self.violation(
                        "failure-answered-success",
                        format!("step {i} open answered Ok"),
                    );
                }
                if let (Err(_), Some(Seed::HeadAfterRefusedOpen)) = (&answer, self.seed) {
                    let slots = self.host.active(self.path()).unwrap().join("0");
                    let mut b = fs::read(&slots).unwrap();
                    b.copy_within(..UNIT, 3 * UNIT);
                    fs::write(&slots, b).unwrap();
                }
                if let Err(e) = &answer {
                    let changed = changed(&before, &published(self.path()));
                    if !changed.is_empty() {
                        self.violation(
                            "refused-open-changed",
                            format!("step {i} open answered {e:?} and changed {changed:?}"),
                        );
                    }
                    // A second open in the same process needs no more space than the first.
                    let second = self.host.open(self.path(), epoch);
                    match second {
                        Ok(h) => {
                            self.handle = Some(h);
                            let used = tree_bytes(self.path());
                            if let Some(&plan) = self.bytes.get(i) {
                                if used > plan {
                                    self.violation(
                                        "second-open-space",
                                        format!("step {i}: {used} bytes after the second open, {plan} after a first"),
                                    );
                                }
                            }
                        }
                        Err(e) => self.violation(
                            "reopen-refused",
                            format!("step {i}: a second open answered {e:?}"),
                        ),
                    }
                }
            }
            Destroy => {
                self.handle = None;
                let answer = self.host.destroy(self.path());
                // A failed destroy may have taken effect: nothing it held stays promised.
                self.promised.clear();
                if answer.is_ok() {
                    self.promised.clear();
                    self.refused.clear();
                    self.submitted.clear();
                    self.epoch = 0;
                }
                self.answered(i, step, &answer, false);
            }
            Free(units) => {
                if let Some(h) = &self.handle {
                    if let Disk::Two(v) = &h.disk {
                        v.borrow_mut().free = units.map(|u| u * UNIT as u64);
                    }
                }
            }
        }
    }

    /// Runs the history, reopens in the same process, then judges every cut image.
    fn go(mut self, plan_bytes: &[u64], cut: bool) -> (Vec<(&'static str, String)>, Vec<u64>) {
        self.bytes = plan_bytes.to_vec();
        let steps = self.history.steps.clone();
        let mut after = Vec::new();
        for (i, &s) in steps.iter().enumerate() {
            self.step(i, s);
            after.push(tree_bytes(self.path()));
        }
        if self.fault.is_none() {
            return (self.violations, after);
        }
        drop(self.handle.take());
        self.reopen();
        if cut {
            self.cut();
        }
        (self.violations, after)
    }

    fn reopen(&mut self) {
        let path = self.root.path().to_owned();
        if !self.created && !path.join("selector").exists() {
            return;
        }
        match self.host.open(&path, self.epoch.max(1)) {
            Ok(mut h) => {
                let rows: BTreeMap<_, _> = all_rows(&h).unwrap_or_default().into_iter().collect();
                self.judge_rows("in the same process", &rows);
                let key = vec![200];
                self.submitted.insert(key.clone(), value(&key, 20));
                if h.commit(&put(&key, 20), Strict).is_ok() {
                    self.handle = Some(h);
                    self.strict_covers();
                    let h = self.handle.take().unwrap();
                    let _ = self.host.close(h);
                }
            }
            Err(e) => {
                let detail = format!("the reopen in the same process answered {e:?}");
                if self.promised.is_empty() {
                    self.violation("reopen-refused", detail);
                } else {
                    self.violation("acknowledged-lost", detail);
                }
            }
        }
    }

    fn judge_rows(&mut self, at: &str, rows: &BTreeMap<Vec<u8>, Vec<u8>>) {
        if let Some((k, _)) = self.promised.iter().find(|(k, v)| rows.get(*k) != Some(v)) {
            self.violation("acknowledged-lost", format!("row {k:?} is missing {at}"));
        }
        if let Some(k) = self.refused.iter().find(|k| rows.contains_key(*k)) {
            self.violation(
                "refusal-applied",
                format!("refused row {k:?} is present {at}"),
            );
        }
        if let Some((k, _)) = rows.iter().find(|(k, v)| self.submitted.get(*k) != Some(v)) {
            self.violation(
                "unsubmitted-row",
                format!("row {k:?} {at} was never submitted"),
            );
        }
    }

    /// Every image the cut model allows of the run's operations, opened by both decoders.
    fn cut(&mut self) {
        let fault = self.fault.unwrap();
        let events = self.host.events.take();
        let mut m = Tree {
            root: self.path().to_owned(),
            files: Vec::new(),
            folders: Vec::new(),
        }
        .model();
        for (i, op) in events.iter().enumerate() {
            if i == fault.at {
                // The failed operation never reached the file system.
                if let (Kind::Lost, NativeOp::Sync(id)) = (fault.kind, op) {
                    m.lose(*id);
                }
                continue;
            }
            m.step(op);
        }
        let mut seen = BTreeSet::new();
        let mut images = Vec::new();
        m.images(self.path(), |image| {
            if seen.insert(digest(&image)) {
                images.push(image);
            }
        });
        for image in images {
            if !image.contains_key("selector") {
                if !self.promised.is_empty() {
                    self.violation("acknowledged-lost", "a cut lost the selector".into());
                }
                continue;
            }
            let (read, written) = self
                .cache
                .borrow_mut()
                .entry(digest(&image))
                .or_insert_with(|| {
                    let read = reader(&image);
                    let every = self.writer_every;
                    let written = if digest(&image) % every == 0 {
                        writer(&image, 100).0
                    } else {
                        read.clone().map(|r| r.0)
                    };
                    (read, written)
                })
                .clone();
            match (&read, &written) {
                (Ok((r, _)), Ok(w)) if r == w => {
                    let rows = w.iter().cloned().collect();
                    self.judge_rows("after a cut", &rows);
                }
                (Ok(_), Ok(_)) => self.violation(
                    "cut-disagree",
                    "the decoders recovered different rows".into(),
                ),
                (Err(e), Ok(_)) => self.violation("cut-reader-refused", e.clone()),
                (Ok(_), Err(e)) => self.violation("cut-writer-refused", e.clone()),
                (Err(r), Err(w)) => {
                    if !self.promised.is_empty() {
                        self.violation(
                            "acknowledged-lost",
                            format!("both decoders refused a cut: {r}; {w}"),
                        );
                    } else {
                        self.violation("cut-refused", format!("{r}; {w}"));
                    }
                }
            }
        }
    }
}

/// The fault-free run, with each operation's step and class.
fn plan(history: &History) -> Plan {
    let run = Run::new(history, None, &Cache::default());
    let root = run.path().to_owned();
    let events = run.host.events.clone();
    let mut ops = Vec::new();
    let mut roles = Roles::default();
    let mut counts = BTreeMap::new();
    let (mut run, mut bytes) = (run, Vec::new());
    for (i, &s) in history.steps.iter().enumerate() {
        run.step(i, s);
        bytes.push(tree_bytes(&root));
        for op in events.take() {
            let class = roles.class(&root, &op);
            let nth = counts.entry((i, class.clone())).or_insert(0);
            *nth += 1;
            ops.push((i, class, *nth));
        }
    }
    assert!(
        run.violations.is_empty(),
        "{}: the fault-free history broke a law: {:?}",
        history.name,
        run.violations
    );
    Plan { ops, bytes }
}

fn kinds(class: &str) -> &'static [Kind] {
    if class.starts_with("sync") {
        &[Kind::Full, Kind::Io, Kind::Lost]
    } else {
        &[Kind::Full, Kind::Io]
    }
}

/// Runs one history with each operation failed in turn, or only the reproductions given.
fn explore(
    history: &History,
    only: Option<&[(usize, String, usize, Kind)]>,
    cut: Option<u64>,
) -> (Vec<Violation>, usize) {
    let plan = plan(history);
    let mut out = Vec::new();
    let mut runs = 0;
    let cache = Cache::default();
    for (at, (step, class, nth)) in plan.ops.iter().enumerate() {
        for &kind in kinds(class) {
            if let Some(only) = only {
                if !only.contains(&(*step, class.clone(), *nth, kind)) {
                    continue;
                }
            }
            runs += 1;
            let mut run = Run::new(history, Some(Fault { at, kind }), &cache);
            run.writer_every = cut.unwrap_or(1);
            let (violations, _) = run.go(&plan.bytes, cut.is_some());
            let what = call(history.steps[*step]);
            for (law, detail) in violations {
                out.push(Violation {
                    instrument: "errors",
                    law,
                    group: what.into(),
                    reproduction: format!("{} {step} {class}#{nth} {}", history.name, kind.name()),
                    detail,
                });
            }
        }
    }
    (out, runs)
}

fn parse(reproduction: &str) -> (String, usize, String, usize, Kind) {
    let (name, rest) = reproduction.split_once(' ').unwrap();
    let (step, rest) = rest.split_once(' ').unwrap();
    let (class, kind) = rest.rsplit_once(' ').unwrap();
    let (class, nth) = class.rsplit_once('#').unwrap();
    let kind = match kind {
        "full" => Kind::Full,
        "io" => Kind::Io,
        "lost-sync" => Kind::Lost,
        other => panic!("unknown fault kind {other}"),
    };
    (
        name.into(),
        step.parse().unwrap(),
        class.into(),
        nth.parse().unwrap(),
        kind,
    )
}

/// The whole exploration: every history, every operation, every kind, with the cut.
/// A strict commit admitted with `units` free grows the live log, with the seal it owes
/// and writes at close, by at most that many units.
fn edge(size: usize, units: u64) -> Option<Violation> {
    let root = tempfile::tempdir().unwrap();
    let host = NativeDirectory::new(PARTITION, Default::default());
    let mut h = host.create(root.path(), 11, 1).unwrap();
    h.commit(&put(&[1], 20), Strict).unwrap();
    let active = host.active(root.path()).unwrap();
    let log = || {
        let e = fs::read_dir(&active)
            .unwrap()
            .map(Result::unwrap)
            .find(|e| e.file_name().to_string_lossy().starts_with('l'))
            .unwrap();
        e.metadata().unwrap().len().next_multiple_of(UNIT as u64)
    };
    let before = log();
    if let Disk::Two(v) = &h.disk {
        v.borrow_mut().free = Some(units * UNIT as u64);
    }
    let answer = h.commit(&put(&[2], size), Strict);
    let closed = host.close(h);
    let grown = (log() - before) / UNIT as u64;
    (answer.is_ok() && grown > units).then(|| Violation {
        instrument: "errors",
        law: "edge-overcommitted",
        group: format!("strict-commit of {size} bytes at the edge of the space"),
        reproduction: format!("space-edge {size} {units}"),
        detail: format!(
            "admitted with {units} free units, the log grew {grown} units by close ({closed:?})"
        ),
    })
}
fn edges(only: Option<&[(usize, u64)]>) -> Vec<Violation> {
    let mut out = Vec::new();
    for size in [20, 80_000] {
        for units in 0..32 {
            if only.is_none_or(|o| o.contains(&(size, units))) {
                out.extend(edge(size, units));
            }
        }
    }
    out
}

fn everything() -> (Vec<Violation>, usize) {
    let (mut all, mut runs) = (edges(None), 64);
    // Each history is explored on its own thread; results keep the histories' order.
    let results: Vec<_> = std::thread::scope(|scope| {
        let threads: Vec<_> = histories()
            .into_iter()
            .map(|h| {
                scope.spawn(move || {
                    let t = std::time::Instant::now();
                    let (v, n) = explore(&h, None, Some(1));
                    println!(
                        "{}: {n} failed operations, {} violations in {:?}",
                        h.name,
                        v.len(),
                        t.elapsed()
                    );
                    (v, n)
                })
            })
            .collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    for (v, n) in results {
        all.extend(v);
        runs += n;
    }
    (grouped(all), runs)
}

fn report(found: &[Violation], failures: &[String]) -> String {
    let mut s = String::new();
    for v in found {
        s += &format!(
            "{} | {} | {} | {} | {}\n",
            v.instrument, v.law, v.group, v.reproduction, v.detail
        );
    }
    s + &failures.join("\n")
}

#[test]
#[ignore = "hourly: every operation of every history fails in turn"]
fn hourly_every_failed_operation_keeps_the_api_promises() {
    let t = std::time::Instant::now();
    let (found, runs) = everything();
    let failures = compare("errors", &found, &|_| true);
    println!(
        "error explorer: {runs} failed operations, {} findings in {:?}",
        found.len(),
        t.elapsed()
    );
    assert!(failures.is_empty(), "{}", report(&found, &failures));
}

/// The gate's subset: each pinned reproduction still breaks its law, and breaks no law
/// that is not pinned.
#[test]
fn failed_operations_find_exactly_the_pinned_findings() {
    let histories = histories();
    let pins = pinned("errors");
    let mut found = Vec::new();
    let edge_pins: Vec<(usize, u64)> = pins
        .iter()
        .filter_map(|p| p.reproduction.strip_prefix("space-edge "))
        .map(|r| {
            r.split_once(' ')
                .map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap()))
                .unwrap()
        })
        .collect();
    found.extend(edges(Some(&edge_pins)));
    for p in pins
        .iter()
        .filter(|p| !p.reproduction.starts_with("space-edge "))
    {
        let (name, step, class, nth, kind) = parse(&p.reproduction);
        let h = histories.iter().find(|h| h.name == name).unwrap();
        let only = [(step, class, nth, kind)];
        // The cut runs only for a law no answer in the same process shows.
        let (quick, _) = explore(h, Some(&only), None);
        let shown = quick
            .iter()
            .any(|v| (v.law, v.group.as_str()) == (p.law.as_str(), p.group.as_str()));
        found.extend(if shown {
            quick
        } else {
            explore(h, Some(&only), Some(64)).0
        });
    }
    let found = grouped(found);
    // A pin is expected here when its reproduction ran.
    let failures = compare("errors", &found, &|_| true);
    assert!(failures.is_empty(), "{}", report(&found, &failures));
}

/// Each law of the explorer refuses its seeded double: a head written after a refused open,
/// and `Full` answered for a strict commit whose row is durable.
#[test]
fn the_error_explorer_refuses_its_seeds() {
    let histories = histories();
    let reopen = histories.iter().find(|h| h.name == "reopen-same").unwrap();
    let plan = plan(reopen);
    // The first operation of the reopen, failed, refuses the open before it writes.
    let at = plan
        .ops
        .iter()
        .position(|(step, ..)| matches!(reopen.steps[*step], Open(_)))
        .unwrap();
    let mut seeded = Run::new(
        reopen,
        Some(Fault { at, kind: Kind::Io }),
        &Cache::default(),
    );
    seeded.seed = Some(Seed::HeadAfterRefusedOpen);
    let (violations, _) = seeded.go(&plan.bytes, false);
    let refused = violations
        .iter()
        .find(|v| v.0 == "refused-open-changed")
        .expect("the seeded head is refused");
    let sound = Run::new(
        reopen,
        Some(Fault { at, kind: Kind::Io }),
        &Cache::default(),
    )
    .go(&plan.bytes, false)
    .0;
    assert!(
        sound.iter().all(|v| v.0 != "refused-open-changed"),
        "{sound:?}"
    );
    let mut seeded = Run::new(&histories[0], None, &Cache::default());
    seeded.seed = Some(Seed::FullAfterDurable);
    let (violations, _) = seeded.go(&plan.bytes, false);
    let applied = violations
        .iter()
        .find(|v| v.0 == "refusal-applied")
        .expect("the seeded refusal is refused");
    println!(
        "seeds: {}: {}; {}: {}",
        refused.0, refused.1, applied.0, applied.1
    );
}
