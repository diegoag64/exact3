//! Lockstep comparison of executed observations, separate from the law witness.
use crate::{Carrier, Prepared, Subject};
use exact_model::{PressMode, Schedule};
use exact_plan::{Plan, Value};
use exact_runner::Runner;
use std::collections::BTreeMap;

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
                        );
                    }
                }
                return;
            }
        };
        let mut left = shell.actual_subject().map_or_else(
            || Snapshot::from([("ended".into(), "true".into())]),
            |s| s.snapshot(p.plan()),
        );
        let mut right = runner.actual_subject().map_or_else(
            || Snapshot::from([("ended".into(), "true".into())]),
            |s| s.snapshot(p.plan()),
        );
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
        report.compare(&left, &right, &prefix.to_text());
    }
}

#[path = "../tests/support/generators.rs"]
mod generators;
pub use generators::*;

#[path = "../tests/support/report.rs"]
mod report;
pub use report::Report;
