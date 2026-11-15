//! Lockstep comparison of executed observations, separate from the law witness.
use crate::{replay_checked, replay_checked_on, Carrier, Prepared, Subject};
use exact_model::{fixtures::Fixture, Command, DoorSubject, PressMode, Schedule};
use exact_plan::{Plan, Value};
use exact_runner::Runner;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestDescription {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}
impl RequestDescription {
    pub fn from_request(r: &exact_runner::Request) -> Self {
        Self {
            method: r.method.clone(),
            url: r.url.clone(),
            headers: r.headers.clone(),
            body: r.body.clone(),
        }
    }
}
const PROBE_READER: &str = "__exact_probe_";
pub type Snapshot = BTreeMap<String, String>;
pub trait Observed: Subject {
    fn snapshot(&self, plan: &Plan) -> Snapshot;
}

pub fn value(v: &Value) -> String {
    let mut s = String::new();
    exact_runner::agent::untyped_json(v, &mut s);
    s
}

pub fn snapshot(
    plan: &Plan,
    kernel: &exact_kernel::Kernel,
    mut read: impl FnMut(&str, &str) -> Option<Value>,
) -> Snapshot {
    let mut out = Snapshot::new();
    let slots = plan
        .slots
        .iter()
        .filter(|r| r.owner.is_none())
        .map(|r| ("slot", plan.str(r.name)));
    let derives = plan
        .derives
        .iter()
        .filter(|r| r.owner.is_none())
        .map(|r| ("derive", plan.str(r.name)));
    let resources = plan
        .resources
        .iter()
        .map(|r| ("resource", plan.str(r.name)));
    for (kind, name) in slots.chain(derives).chain(resources) {
        let key = name
            .strip_prefix("probe_")
            .map_or_else(|| format!("{kind}/{name}"), |n| n.replace('_', "/"));
        out.insert(
            key,
            read(kind, name).as_ref().map_or("absent".into(), value),
        );
    }
    let mut stack = kernel.roots();
    stack.reverse();
    let mut texts = vec![];
    while let Some(id) = stack.pop() {
        let n = kernel.node(id).expect("mounted node");
        if !n
            .props
            .str(exact_kernel::PropId::TestId)
            .is_some_and(|id| id.starts_with(PROBE_READER))
        {
            for p in [exact_kernel::PropId::Text, exact_kernel::PropId::Value] {
                if let Some(t) = n.props.str(p) {
                    texts.push(t.to_owned());
                }
            }
        }
        stack.extend(n.children().into_iter().rev());
    }
    out.insert("texts".into(), format!("{texts:?}"));
    out
}
impl Observed for Runner<Carrier> {
    fn snapshot(&self, p: &Plan) -> Snapshot {
        snapshot(p, self.kernel(), |kind, n| match kind {
            "slot" => self.slot(n).cloned(),
            "derive" => self.derive(n).cloned(),
            _ => self.resource(n).cloned(),
        })
    }
}

/// Add readers for every flag through Contract, so both engines execute their VM inputs.
pub fn probes(source: &str) -> Result<Plan, String> {
    let plan = contract::compile(source).map_err(|e| e.to_string())?;
    let mut readers = String::new();
    let resources = plan
        .resources
        .iter()
        .map(|r| ("resource", plan.str(r.name)));
    let mutations = plan
        .mutations
        .iter()
        .map(|r| ("mutation", plan.str(r.name)));
    for (kind, name) in resources.chain(mutations) {
        for line in include_str!("../programs/probes.contract")
            .lines()
            .filter(|l| kind == "resource" || !l.contains("_current"))
        {
            readers.push_str(&line.replace("KIND", kind).replace("NAME", name));
            readers.push('\n');
        }
    }
    // The probes are real readers: their settled values participate in a queue
    // basis on both executors, while unrelated unread derives stay unread.
    let (head, body) = source
        .split_once("  view\n")
        .ok_or("add a root view for observation probes")?;
    let end = body.find("\ncomponent ").map_or(body.len(), |i| i + 1);
    let mounted: String = readers
        .lines()
        .filter_map(|line| line.strip_prefix("  derive "))
        .map(|line| {
            let name = line.split(" =").next().unwrap();
            format!("      text `${{{name}}}` testId=\"{PROBE_READER}{name}\"\n")
        })
        .collect();
    let nested: String = body[..end]
        .lines()
        .map(|line| format!("  {line}\n"))
        .collect();
    contract::compile(&format!(
        "{head}{readers}  view\n    column\n{mounted}{nested}{}",
        &body[end..]
    ))
    .map_err(|e| e.to_string())
}

#[derive(Default, Debug)]
pub struct Report {
    pub steps: usize,
    pub reached: BTreeSet<String>,
    pub schedules: usize,
    pub not_compared: BTreeMap<String, usize>,
    pub defects: BTreeMap<String, (usize, String)>,
    pub allowed: BTreeMap<String, (usize, String)>,
}
impl Report {
    pub fn compare(
        &mut self,
        left: &Snapshot,
        right: &Snapshot,
        schedule: &str,
        allowed: &[String],
    ) {
        for key in left.keys().chain(right.keys()).collect::<BTreeSet<_>>() {
            if left.get(key) == right.get(key) {
                continue;
            }
            let rows = if allowed.contains(key) {
                &mut self.allowed
            } else {
                &mut self.defects
            };
            let detail = format!(
                "{schedule}\nshell={:?}; runner={:?}",
                left.get(key),
                right.get(key)
            );
            let row = rows.entry(key.clone()).or_insert((0, detail.clone()));
            row.0 += 1;
            if detail.lines().count() < row.1.lines().count() {
                row.1 = detail;
            }
        }
    }
    pub fn clean(&self) -> bool {
        self.defects.is_empty()
    }
}

fn explained_fields(f: &exact_explore::Failure, p: &Prepared) -> Vec<String> {
    if f.law != exact_explore::Law::RefusedCheckpoint {
        return vec![];
    }
    let Some(Command::Deliver { ticket, .. }) = f.schedule.commands.last() else {
        return vec![];
    };
    let mut subject = p.subject(PressMode::Posted);
    for c in &f.schedule.commands[..f.schedule.commands.len() - 1] {
        if subject.try_step(c.clone()).is_err() {
            return vec![];
        }
    }
    let Some(name) = subject.bound_name(*ticket) else {
        return vec![];
    };
    let kind = if p
        .plan()
        .mutations
        .iter()
        .any(|m| p.plan().str(m.name) == name)
    {
        "mutation"
    } else {
        "resource"
    };
    let mut fields = vec!["verdict".into()];
    fields.extend(
        [
            "pending",
            "failed",
            "failure/code",
            "failure/message",
            "failure/reason",
        ]
        .map(|flag| format!("{kind}/{name}/{flag}")),
    );
    fields
}

/// Each schedule is replayed independently; every differing field is retained.
pub fn replay<S: Observed>(p: &Prepared, schedule: &Schedule, report: &mut Report) {
    let mut shell = p.subject_with::<S>(PressMode::Posted);
    let mut runner = p.subject(PressMode::Posted);
    report.schedules += 1;
    for (i, command) in schedule.commands.iter().enumerate() {
        if let Err(e) = runner.can_step(command) {
            *report.not_compared.entry(e.lacks).or_default() += 1;
            return;
        }
        if let Err(e) = shell.can_step(command) {
            *report.not_compared.entry(e.lacks).or_default() += 1;
            return;
        }

        let a = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            shell.try_step(command.clone()).unwrap()
        }));
        let b = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            runner.try_step(command.clone()).unwrap()
        }));
        let prefix = Schedule {
            commands: schedule.commands[..=i].to_vec(),
            ..schedule.clone()
        };
        let (a, b) = match (a, b) {
            (Ok(a), Ok(b)) => (a, b),
            (a, b) => {
                for (kind, failed) in [
                    ("shell-execution", a.is_err()),
                    ("runner-execution", b.is_err()),
                ] {
                    if failed {
                        report.compare(
                            &Snapshot::from([(kind.into(), "panicked".into())]),
                            &Snapshot::from([(kind.into(), "completed".into())]),
                            &prefix.to_text(),
                            &[],
                        );
                    }
                }
                return;
            }
        };
        let allowed = if replay_checked_on::<S>(p, &prefix) == Ok(None) {
            replay_checked(p, &prefix)
                .ok()
                .flatten()
                .map(|f| explained_fields(&f, p))
                .unwrap_or_default()
        } else {
            vec![]
        };
        let mut left = shell.actual_subject().unwrap().snapshot(p.plan());
        let mut right = runner.actual_subject().unwrap().snapshot(p.plan());
        let cancelled_a = shell.take_cancelled();
        let cancelled_b = runner.take_cancelled();
        for (out, verdict, released, cancelled) in [
            (&mut left, a.verdict, &shell.actual_releases, cancelled_a),
            (&mut right, b.verdict, &runner.actual_releases, cancelled_b),
        ] {
            out.insert("verdict".into(), format!("{verdict:?}"));
            out.insert("released".into(), format!("{released:?}"));
            out.insert("cancelled".into(), format!("{cancelled:?}"));
        }
        report.steps += 1;
        report.compare(&left, &right, &prefix.to_text(), &allowed);
    }
}

/// Breadth-first histories from the explorer's own alphabet, without stopping at a finding.
pub fn schedules(p: &Prepared, bound: usize) -> Vec<Schedule> {
    let app = Fixture::from_id(p.subject_id()).unwrap();
    let mut histories = vec![app.setup()];
    let mut out = vec![];
    for _ in 0..bound {
        let mut next = vec![];
        for commands in histories {
            let mut subject = p.subject(PressMode::Posted);
            if commands
                .iter()
                .any(|c| subject.try_step(c.clone()).is_err())
            {
                continue;
            }
            for c in exact_explore::alphabet(&subject.observe(), app) {
                let mut commands = commands.clone();
                commands.push(c);
                out.push(Schedule {
                    scenario: app as u16,
                    seed: 0,
                    commands: commands.clone(),
                });
                next.push(commands);
            }
        }
        histories = next;
    }
    out
}

/// Mutation cardinality, trapping continuation, mode and sends per action are independent.
pub fn mutation_program(mode: &str, count: usize, trap: bool, sends: usize) -> String {
    let rows: String = (0..count)
        .map(|i| {
            include_str!("../programs/mutation.contract")
                .replace("INDEX", &i.to_string())
                .replace("MODE", if mode == "parallel" { "queue" } else { mode })
                .replace("DIVISOR", if trap && i == 0 { "0" } else { "1" })
        })
        .collect();
    let sends: String = (0..count)
        .flat_map(|i| (0..sends).map(move |_| format!("    send saved{i} = read({i})\n")))
        .collect();
    include_str!("../programs/mutations.contract")
        .replace("ROWS", &rows)
        .replace("SENDS", &sends)
}

pub fn status_program(status: &str, reverse: bool, open: bool) -> String {
    let mut rows = [
        "  resource more = read(1) when quiet as shape number else empty()\n",
        "  resource count = read(2) when open as shape number else empty()\n",
    ];
    rows.rotate_left(usize::from(reverse));
    include_str!("../programs/status.contract")
        .replace("STATUS", status)
        .replace("OPEN", if open { "true" } else { "false" })
        .replace("ROWS", &rows.concat())
}

pub fn instance_program(count: usize, resource: bool) -> String {
    include_str!("../programs/instances.contract")
        .replace("INITIAL", ["[]", "[1]", "[1, 2]"][count])
        .replace(
            "RESOURCE",
            if resource {
                "  resource answer = read(id) for id in ids.filter(x => enabled) as shape number"
            } else {
                ""
            },
        )
        .replace(
            "TEXT",
            if resource {
                "      text `${answer.length}`"
            } else {
                ""
            },
        )
}

/// Resource modes and send shapes are a closed product over one source template.
pub fn async_programs() -> Vec<(String, usize, String)> {
    let template = include_str!("../programs/resources.contract");
    ["queue", "parallel"]
        .into_iter()
        .flat_map(|mode| {
            ["", "    send saved = read(2)\n", "    saved = some(99)\n"]
                .into_iter()
                .enumerate()
                .map(move |(shape, tail)| {
                    let source = template.replace("MODE", mode).replace("TAIL", tail);
                    (mode.into(), shape, source)
                })
        })
        .collect()
}
