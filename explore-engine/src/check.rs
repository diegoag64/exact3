use crate::{Boundary, Harness, Subject};
use exact_explore_runner::{CannotTake, Prepared, differential::Observed};
use exact_model::{PressMode, Schedule, Verdict, fixtures::Fixture};
use exact_plan::Value;
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub struct Comparison {
    pub differences: Vec<Difference>,
    pub runner_cannot_take: Option<CannotTake>,
    pub engine_cannot_take: Option<CannotTake>,
    pub not_driven: Vec<(usize, &'static str)>,
    pub compared: usize,
    pub blocked_steps: usize,
}

#[derive(Debug)]
pub struct Difference {
    pub kind: String,
    pub step: usize,
    pub detail: String,
}

#[derive(Default)]
struct Reference {
    pending: BTreeMap<u64, String>,
    slots: BTreeMap<String, String>,
    text: String,
    deadline: Option<u64>,
}

impl Reference {
    fn read(runner: Option<&impl Observed>, prepared: &Prepared) -> Self {
        let Some(runner) = runner else {
            return Self::default();
        };
        let mut snapshot = runner.snapshot(prepared.plan());
        // The fixture's first text is the numeric content row; the remaining rows are controls.
        let text = snapshot.remove("texts").expect("runner scene text");
        let first = text
            .strip_prefix("[\"")
            .and_then(|text| text.split_once('"'));
        let (text, _) = first.expect("fixture renders p0/p1/p2/valid");
        Self {
            pending: runner
                .pending()
                .into_iter()
                .map(|(target, ticket)| (ticket, target))
                .collect(),
            slots: snapshot
                .into_iter()
                .filter_map(|(key, value)| Some((key.strip_prefix("slot/")?.into(), value)))
                .collect(),
            text: text.into(),
            deadline: runner.timer().map(|(due, _)| due.to_bits()),
        }
    }

    fn calls_since(&self, before: &Self, app: Fixture) -> Vec<(String, String, Vec<u8>)> {
        let args = Value::list(vec![]).to_bytes();
        self.pending
            .iter()
            .filter(|(id, _)| !before.pending.contains_key(id))
            .map(|(_, target)| {
                // These counterparts send zero-argument calls. The request's native ticket supplies
                // its order and target, and the authored source is fixed per target.
                let source = match (app, target.as_str()) {
                    (Fixture::MutationRefetch | Fixture::DurableOrdered, "primary")
                    | (Fixture::Subscription, "secondary") => "mutate",
                    _ => "reply",
                };
                (target.clone(), source.into(), args.clone())
            })
            .collect()
    }

    fn writes_since(&self, before: &Self) -> BTreeMap<String, Vec<String>> {
        self.slots
            .iter()
            .filter(|(name, value)| before.slots.get(*name) != Some(*value))
            .map(|(name, value)| (name.clone(), vec![value.clone()]))
            .collect()
    }
}

impl Harness {
    pub fn compare(&self, runner: &Prepared, schedule: &Schedule) -> Comparison {
        self.compare_on(runner, schedule, self.subject(PressMode::Posted))
    }

    pub(crate) fn compare_on<E: Boundary>(
        &self,
        runner: &Prepared,
        schedule: &Schedule,
        mut engine: Subject<'_, E>,
    ) -> Comparison {
        let mut report = Comparison::default();
        let mut subject = runner.subject(PressMode::Posted);
        let mut before = Reference::read(subject.actual_subject(), runner);
        for (step, command) in schedule.commands.iter().enumerate() {
            let expected = advance(&mut report.runner_cannot_take, || {
                subject.try_step(command.clone())
            });
            let observed = advance(&mut report.engine_cannot_take, || {
                engine.try_step(command.clone())
            });
            let (Some(expected), Some(observed)) = (expected, observed) else {
                report.blocked_steps += 1;
                continue;
            };
            let after = Reference::read(subject.actual_subject(), runner);
            if let Some(reason) = engine.not_driven() {
                report.not_driven.push((step, reason));
            } else {
                report.compared += 1;
                let differences = &mut report.differences;
                let mut add = |kind: &str, detail: String| {
                    differences.push(Difference {
                        kind: kind.into(),
                        step,
                        detail,
                    });
                };
                // Drop runs the fixture's cancellation action. The runner's synthetic transport
                // label distinguishes Drop from a delivered reply, while the action returns Accepted.
                let expected_verdict = if engine.dropped && expected.verdict == Verdict::Dropped {
                    Verdict::Accepted
                } else {
                    expected.verdict
                };
                if observed.verdict != expected_verdict {
                    add(
                        &format!("verdict/{expected_verdict:?}/{:?}", observed.verdict),
                        format!("runner {expected_verdict:?}, engine {:?}", observed.verdict),
                    );
                }
                if let Some(host) = &engine.host {
                    let actual = &host.effects;
                    let calls = after.calls_since(&before, self.app);
                    let writes = after.writes_since(&before);
                    for (kind, detail) in [
                        unequal("calls", &calls, &actual.calls),
                        unequal("writes", &writes, &actual.writes),
                        unequal("deadlines", &after.deadline, &actual.deadline),
                        unequal("content", &after.text, &host.content),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        add(kind, detail);
                    }
                }
            }
            before = after;
        }
        report
    }
}

fn advance<T>(
    blocked: &mut Option<CannotTake>,
    step: impl FnOnce() -> Result<T, CannotTake>,
) -> Option<T> {
    if blocked.is_some() {
        return None;
    }
    step().map_err(|reason| *blocked = Some(reason)).ok()
}

fn unequal<T: std::fmt::Debug + PartialEq>(
    kind: &'static str,
    expected: &T,
    actual: &T,
) -> Option<(&'static str, String)> {
    (expected != actual).then(|| (kind, format!("runner {expected:?}, engine {actual:?}")))
}
