#[allow(dead_code)]
#[path = "../../../host/tests/support/receipt_reference.rs"]
mod receipt_reference;
use super::explorer::ShellSubject;
use super::*;
use diff::{Observed, Report, Snapshot};
use exact_explore_runner::{differential as diff, Carrier, Prepared, Subject};
use exact_model::fixtures::Fixture;
use exact_runner::{FailureKind, Outcome, Response, Runner};

impl<const SEED: u8> Observed for ShellSubject<SEED> {
    fn snapshot(&self, plan: &Plan) -> Snapshot {
        let state = self.0.observation_state();
        let mut out = diff::snapshot(plan, &self.0.kernel, |kind, name| match kind {
            "slot" => plan
                .slots
                .iter()
                .position(|r| plan.str(r.name) == name)
                .map(|i| state.slots[i].clone()),
            "derive" => plan
                .derives
                .iter()
                .find(|r| plan.str(r.name) == name && name != "unread")
                .and_then(|r| self.0.value(&state, None, r.body, &[], &[]).ok()),
            _ => plan
                .resources
                .iter()
                .position(|r| plan.str(r.name) == name)
                .and_then(|i| state.resources[i].value.as_ref().map(|v| v.read(plan))),
        });
        if SEED == 4
            && self
                .0
                .turns
                .last()
                .is_some_and(|t| t.verdict == Verdict::CommitRefused)
        {
            out.insert("unrelated/record".into(), "wrong".into());
        }
        out
    }
}

fn fixture_report(report: &mut Report, long: bool) {
    for app in Fixture::ALL {
        let p = Prepared::compile(app)
            .unwrap()
            .with_plan(diff::probes(Prepared::source(app)).unwrap());
        for schedule in diff::schedules(&p, if long { 2 } else { 1 }) {
            diff::replay::<ShellSubject>(&p, &schedule, report);
        }
    }
    for row in exact_explore_runner::known_findings().unwrap() {
        let app = Fixture::from_id(row.schedule.scenario).unwrap();
        let p = Prepared::compile(app)
            .unwrap()
            .with_host(row.host)
            .with_plan(diff::probes(Prepared::source(app)).unwrap());
        diff::replay::<ShellSubject>(&p, &row.schedule, report);
        diff::replay::<ShellSubject>(&p, &row.control, report);
    }
}

pub(super) struct Pair {
    pub(super) shell: ShellSubject,
    pub(super) runner: Runner<Carrier>,
    pub(super) plan: Plan,
    pub(super) issued: Vec<(Capability, u64)>,
    receipts: exact_scene::Producer,
    receipt_walk: receipt_reference::Producer,
    spent: std::collections::BTreeSet<u64>,
    pub(super) history: String,
    seed: Option<String>,
    pub(super) defer_land: bool,
    pub(super) boot_verdict: Verdict,
    pub(super) last_cancelled: Vec<u64>,
}
impl Pair {
    pub(super) fn boot() -> Self {
        Self::program(include_str!("../apps/differential.contract"))
    }
    pub(super) fn program(source: &str) -> Self {
        Self::program_seed(source, None)
    }
    pub(super) fn program_seed(source: &str, seed: Option<Seed>) -> Self {
        Self::plan_seed(diff::probes(source).unwrap(), seed)
    }
    pub(super) fn plan_seed(plan: Plan, seed: Option<Seed>) -> Self {
        let p = Prepared::compile(Fixture::Counter)
            .unwrap()
            .with_plan(plan.clone());
        let shell = ShellSubject::prepared(&p, seed);
        let boot_verdict = shell.0.turns.last().unwrap().verdict;
        Self {
            shell,
            runner: <Runner<Carrier> as Subject>::boot(&p, vec![]),
            plan,
            issued: vec![],
            receipts: exact_scene::Producer::new(1, 1).unwrap(),
            receipt_walk: receipt_reference::Producer::new(1, 1).unwrap(),
            spent: Default::default(),
            history: "declared\nboot".into(),
            seed: None,
            defer_land: false,
            boot_verdict,
            last_cancelled: vec![],
        }
    }
    pub(super) fn check(
        &mut self,
        report: &mut Report,
        a: Verdict,
        b: Verdict,
        _before: Vec<(String, u64)>,
        _delivering: Option<u64>,
    ) {
        // Compare both publications after every generated turn, including empty attempts.
        self.shell.0.layout().unwrap();
        let facts = self.shell.0.facts();
        for _ in 0..2 {
            let actual = self.receipts.publish(&self.shell.0.kernel, &facts).unwrap();
            let expected = self.receipt_walk.publish(&self.shell.0.kernel, &facts).unwrap();
            assert_eq!(serde_json::to_vec(&actual).unwrap(), serde_json::to_vec(&expected).unwrap(), "{}", self.history);
            if let Some(r) = actual {
                let h = r.header;
                let ack = exact_scene::Acknowledgement::new(h.session, h.revision, h.generation);
                self.receipts.acknowledge(&ack).unwrap();
                self.receipt_walk.acknowledge(&ack).unwrap();
            }
        }
        let sw = self.shell.0.take_work();
        let rw = self.runner.take_requests();
        let mut left = self.shell.snapshot(&self.plan);
        let mut right = self.runner.snapshot(&self.plan);
        left.insert(
            "commands".into(),
            format!("{:?}", self.shell.0.take_commands()),
        );
        right.insert(
            "commands".into(),
            format!(
                "{:?}",
                self.runner
                    .take_commands()
                    .into_iter()
                    .map(|c| (c.name, c.args))
                    .collect::<Vec<_>>()
            ),
        );
        left.insert(
            "queues".into(),
            format!("{:?}", self.shell.0.observed_queues()),
        );
        let queued = self.runner.queued();
        right.insert(
            "queues".into(),
            format!(
                "{:?}",
                self.plan
                    .mutations
                    .iter()
                    .map(|m| queued
                        .iter()
                        .find(|(n, _)| n == self.plan.str(m.name))
                        .map_or(0, |(_, count)| *count))
                    .collect::<Vec<_>>()
            ),
        );
        let (contents, pending) = self.runner.queue_observation();
        left.insert(
            "queue-contents".into(),
            format!("{:?}", self.shell.0.state.waiting),
        );
        right.insert("queue-contents".into(), format!("{:?}", contents));
        left.insert(
            "pending-flags".into(),
            format!("{:?}", self.shell.0.state.pending_mutations),
        );
        right.insert("pending-flags".into(), format!("{:?}", pending));
        left.insert("verdict".into(), format!("{a:?}"));
        right.insert("verdict".into(), format!("{b:?}"));
        left.insert(
            "released".into(),
            format!(
                "{:?}",
                sw.iter()
                    .map(|w| diff::RequestDescription {
                        method: w.method.clone(),
                        url: w.url.clone(),
                        headers: w.headers.clone(),
                        body: w.body.clone()
                    })
                    .collect::<Vec<_>>()
            ),
        );
        right.insert(
            "released".into(),
            format!(
                "{:?}",
                rw.iter()
                    .map(|w| diff::RequestDescription::from_request(&w.request))
                    .collect::<Vec<_>>()
            ),
        );
        self.last_cancelled = self.shell.take_cancelled();
        left.insert("cancelled".into(), format!("{:?}", self.last_cancelled));
        right.insert(
            "cancelled".into(),
            format!(
                "{:?}",
                <Runner<Carrier> as Subject>::take_cancelled(&mut self.runner)
            ),
        );
        for (a, b) in sw.into_iter().zip(rw) {
            self.issued.push((a.capability, b.ticket));
        }
        if let Some(field) = &self.seed {
            left.insert(field.clone(), "seeded wrong observation".into());
        }
        if left != right {
            println!(
                "FOUND {} at {}",
                self.history.lines().next().unwrap(),
                self.history.lines().last().unwrap()
            );
        }
        super::record::compare(&self.shell.0, report, &self.history);
        report.steps += 1;
        report.compare(&left, &right, &self.history, &[]);
    }
    pub(super) fn start(report: &mut Report) -> Self {
        let mut pair = Self::boot();
        report.schedules += 1;
        pair.check(report, Verdict::Accepted, Verdict::Accepted, vec![], None);
        pair
    }
    pub(super) fn act(&mut self, name: &str, report: &mut Report) {
        self.history.push_str(&format!("\nact {name}"));
        let before = self.runner.pending();
        let a = if self.shell.act(name, vec![]).is_ok() {
            Verdict::Accepted
        } else {
            Verdict::CommitRefused
        };
        let (result, trace) = self.runner.trace_queue_branches(|r| r.act(name, vec![]));
        branches(report, trace);
        let b = if result.is_ok() {
            Verdict::Accepted
        } else {
            Verdict::CommitRefused
        };
        self.check(report, a, b, before, None);
    }
    pub(super) fn land(&mut self, report: &mut Report) {
        self.history.push_str("\nland");
        let a = self.shell.0.land();
        let (advanced, trace) = self.runner.trace_queue_branches(|r| r.land_then());
        branches(report, trace);
        let error = advanced.error;
        let b = if error.is_some() {
            Verdict::CommitRefused
        } else {
            Verdict::Accepted
        };
        report.compare(
            &Snapshot::from([(
                "land-refusal".into(),
                refusal(self.shell.0.last_refusal.as_deref()),
            )]),
            &Snapshot::from([(
                "land-refusal".into(),
                refusal(error.as_ref().map(|e| format!("{e:?}")).as_deref()),
            )]),
            &self.history,
            &[],
        );
        self.check(report, a, b, vec![], None);
    }
    pub(super) fn reply(&mut self, i: usize, status: u16, body: &str, report: &mut Report) {
        self.history
            .push_str(&format!("\nreply {i} {status} {body}"));
        let (cap, ticket) = self.issued[i].clone();
        let before = self.runner.pending();
        let held = self.runner.holds(ticket);
        let reply = if status == 0 {
            Reply::Failed {
                kind: exact_engine_api::FailureKind::Network,
                message: body.into(),
            }
        } else {
            Reply::Response {
                status,
                headers: vec![],
                body: body.as_bytes().to_vec(),
            }
        };
        let outcome = if status == 0 {
            Outcome::Failed {
                kind: FailureKind::Network,
                message: body.into(),
            }
        } else {
            Outcome::Response(Response {
                status,
                headers: vec![],
                body: body.as_bytes().to_vec(),
            })
        };
        let a = self.shell.0.deliver(&cap, reply);
        let (result, trace) = self
            .runner
            .trace_queue_branches(|r| r.fulfill(ticket, outcome));
        branches(report, trace);
        let b = if !held {
            if self.spent.contains(&ticket) {
                Verdict::Consumed
            } else {
                Verdict::Cancelled
            }
        } else if result.is_err() {
            Verdict::CommitRefused
        } else {
            Verdict::Accepted
        };
        if held {
            self.spent.insert(ticket);
        }
        if !self.defer_land {
            self.runner.land_then();
            self.shell.0.land();
        }
        self.check(report, a, b, before, Some(ticket));
    }
}

fn declared_report(report: &mut Report, long: bool) {
    let replies = [
        (200, r#"{"value":2,"note":"ok"}"#),
        (200, r#"{"value":2,"note":"ok","extra":3}"#),
        (200, r#"{"value":2}"#),
        (200, "not json"),
        (200, r#"{"value":"wrong"}"#),
        (200, "{}"),
        (404, r#"{"value":4}"#),
        (500, r#"{"value":5}"#),
        (0, "connection closed"),
    ];
    for target in 0..5 {
        for (status, body) in replies {
            let mut p = Pair::start(report);
            if target >= 3 {
                p.act(if target == 3 { "save" } else { "trap" }, report);
            }
            let body = if (target == 1 || target == 2)
                && status == 200
                && body != "{}"
                && body != "not json"
            {
                format!(r#"{{"data":{body}}}"#)
            } else {
                body.into()
            };
            p.reply(target.min(3), status, &body, report);
            if target == 4 {
                p.reply(3, status, &body, report);
            }
        }
    }
    for target in [1, 2] {
        let mut p = Pair::start(report);
        p.reply(target, 200, r#"{"value":2}"#, report);
    }
    let mut p = Pair::start(report);
    p.reply(
        2,
        200,
        r#"{"errors":[{"message":"blocked","extensions":{"code":"DENIED"}}]}"#,
        report,
    );
    let mut p = Pair::start(report);
    p.reply(0, 200, r#"{"value":2,"note":"ok"}"#, report);
    p.act("close", report);
    p.act("reopen", report);
    p.reply(3, 200, r#"{"value":3,"note":"ok"}"#, report);
    let mut p = Pair::start(report);
    p.act("save", report);
    p.reply(3, 200, r#"{"value":2,"note":"ok"}"#, report);
    p.act("save", report);
    p.reply(4, 500, "failed", report);
    let mut p = Pair::start(report);
    p.act("save", report);
    p.act("save", report);
    p.reply(3, 200, r#"{"value":1}"#, report);
    p.reply(4, 200, r#"{"value":2}"#, report);
    if long {
        for first in 0..replies.len() {
            for second in 0..replies.len() {
                let mut p = Pair::start(report);
                p.act("save", report);
                p.act("save", report);
                for (index, variant) in [(4, second), (3, first)] {
                    p.reply(index, replies[variant].0, replies[variant].1, report);
                }
            }
        }
    }
}

fn run(long: bool) -> Report {
    let mut report = Report::default();
    fixture_report(&mut report, long);
    declared_report(&mut report, long);
    assert!(report.schedules > 0 && report.steps > 0);
    println!("DIFFERENTIAL {report:#?}");
    report
}
#[test]
fn differential_bounded() {
    assert!(run(false).clean());
}
#[test]
#[ignore = "long differential"]
fn differential_long() {
    assert!(run(true).clean());
}
#[test]
fn differential_refuses_each_seeded_observation() {
    let mut p = Pair::boot();
    p.shell.0.take_work();
    let mut observation = p.shell.snapshot(&p.plan);
    for field in ["released", "cancelled", "verdict"] {
        observation.insert(field.into(), "original".into());
    }
    println!(
        "negative fixtures: {} seeded shell observations",
        observation.len()
    );
    for key in observation.keys() {
        let mut seeded = Pair::boot();
        seeded.seed = Some(key.clone());
        let mut report = Report::default();
        seeded.check(
            &mut report,
            Verdict::Accepted,
            Verdict::Accepted,
            vec![],
            None,
        );
        assert_eq!(
            report.defects.keys().collect::<Vec<_>>(),
            vec![key],
            "{key}"
        );
    }
}

fn resource_report(seed: Option<Seed>) -> Report {
    let mut report = Report::default();
    let programs = diff::async_programs();
    assert_eq!(programs.len(), 6);
    for (mode, shape, source) in programs {
        for reverse in [false, true] {
            let mut p = Pair::program_seed(&source, seed);
            p.history = format!("generated {mode}/{shape}/{reverse}\nboot");
            report.schedules += 1;
            p.check(
                &mut report,
                Verdict::Accepted,
                Verdict::Accepted,
                vec![],
                None,
            );
            // Declaration order must not release first while second is pending.
            let issued = |p: &Pair, name: &str| {
                p.issued
                    .iter()
                    .rposition(|(cap, _)| {
                        match &p.shell.0.state.issued[&Shell::info(cap).ticket].0 {
                            Target::Resource(r) => p.plan.str(p.plan.resources[*r].name) == name,
                            Target::Mutation(m, _, _) => {
                                p.plan.str(p.plan.mutations[*m].name) == name
                            }
                        }
                    })
                    .unwrap()
            };
            let shown = issued(&p, "shown");
            let second = issued(&p, "second");
            p.reply(shown, 200, "11", &mut report);
            p.reply(second, 200, "20", &mut report);
            let first = issued(&p, "first");
            p.reply(first, 200, "10", &mut report);
            // A, B, A keeps B visible while A is asked again.
            p.act("b", &mut report);
            let b = issued(&p, "shown");
            p.reply(b, 200, "22", &mut report);
            p.act("a", &mut report);
            let a = issued(&p, "shown");
            p.reply(a, 0, "connection closed", &mut report);
            p.act("close", &mut report);
            p.act("reopen", &mut report);
            let again = issued(&p, "shown");
            p.reply(again, 200, "33", &mut report);
            // One send uses two actions; two sends exercise one candidate.
            p.act("save", &mut report);
            if shape == 0 {
                p.act("save", &mut report);
            }
            let start = p.issued.len();
            if mode == "parallel" && reverse && shape != 2 {
                let newer = issued(&p, "saved");
                p.reply(newer, 200, "2", &mut report);
                p.reply(newer - 1, 200, "1", &mut report);
            } else {
                // A queue releases its second send only when land_then drains next.
                let old = if mode == "parallel" {
                    start - 2
                } else {
                    start - 1
                };
                p.reply(old, 200, "1", &mut report);
                let new = issued(&p, "saved");
                if new != old {
                    p.reply(new, 200, "2", &mut report);
                }
            }
        }
    }

    report
}
fn generated_report(seed: Option<Seed>) -> Report {
    let started = std::time::Instant::now();
    let mut report = resource_report(seed);
    for mode in ["", "queue", "parallel"] {
        for (count, sends) in [(1, 1), (1, 2), (2, 1)] {
            if mode.is_empty() && sends == 2 {
                continue;
            }
            for trap in [false, true] {
                let source = diff::mutation_program(mode, count, trap, sends);
                for reverse in [false, true] {
                    for first in [200, 0, 500] {
                        for second in [200, 0, 500] {
                            for assign in [false, true] {
                                for deferred in [false, true] {
                                    for gap in [false, true] {
                                        if seed.is_some()
                                            && (mode == "queue" || sends != 1 || assign || gap)
                                        {
                                            continue;
                                        }
                                        let name = format!("mutation/{mode}/{count}x{sends}/trap={trap}/reverse={reverse}/outcomes={first},{second}/assign={assign}/gap={gap}/deferred={deferred}");
                                        let mut plan = diff::probes(&source).unwrap();
                                        if mode == "parallel" {
                                            for m in &mut plan.mutations {
                                                m.mode = exact_plan::MutationMode::Parallel;
                                            }
                                        }
                                        let mut p = Pair::plan_seed(plan, seed);
                                        p.history = name;
                                        report.schedules += 1;
                                        p.check(
                                            &mut report,
                                            p.boot_verdict,
                                            Verdict::Accepted,
                                            vec![],
                                            None,
                                        );
                                        p.defer_land = true;
                                        p.act("save", &mut report);
                                        if count * sends == 1 && !gap {
                                            p.act("save", &mut report);
                                        }
                                        // Queue admission exposes only the first request until landing.
                                        for (step, status) in
                                            [first, second].into_iter().enumerate()
                                        {
                                            let index = if (mode == "queue" && count == 1)
                                                || (gap && count * sends == 1)
                                            {
                                                step
                                            } else if reverse {
                                                1 - step
                                            } else {
                                                step
                                            };
                                            if index < p.issued.len() {
                                                p.reply(
                                                    index,
                                                    status,
                                                    if status == 200 { "2" } else { "failed" },
                                                    &mut report,
                                                );
                                            } else {
                                                *report.not_compared.entry("request waits behind a refused continuation".into()).or_default() += 1;
                                            }
                                            if step == 0 && gap {
                                                p.act("save", &mut report);
                                            }
                                            if step == 0 && assign {
                                                p.act("assign0", &mut report);
                                            }
                                            if !deferred || (mode == "queue" && count == 1) {
                                                p.land(&mut report);
                                            }
                                        }
                                        p.land(&mut report);
                                        p.land(&mut report);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    for status in [
        "not pending(count)",
        "not failed(count)",
        "not current(count)",
        "failure(count) == none",
    ] {
        for reverse in [false, true] {
            for open in [false, true] {
                let mut p = Pair::program_seed(&diff::status_program(status, reverse, open), seed);
                p.history = format!("status/{status}/reverse={reverse}/open={open}");
                report.schedules += 1;
                p.check(&mut report, p.boot_verdict, Verdict::Accepted, vec![], None);
                if p.boot_verdict == Verdict::Accepted {
                    p.act("show", &mut report);
                }
            }
        }
    }
    for separate in [false, true] {
        for size in [
            exact_runner::runner::QUEUE_BOUND - 1,
            exact_runner::runner::QUEUE_BOUND,
            exact_runner::runner::QUEUE_BOUND + 1,
        ] {
            let mut plan = diff::probes(&diff::mutation_program(
                "parallel",
                1,
                false,
                if separate { 1 } else { size },
            ))
            .unwrap();
            plan.mutations[0].mode = exact_plan::MutationMode::Parallel;
            let mut p = Pair::plan_seed(plan, seed);
            p.history = format!("bound/separate={separate}/size={size}");
            report.schedules += 1;
            p.check(&mut report, p.boot_verdict, Verdict::Accepted, vec![], None);
            for _ in 0..if separate { size } else { 1 } {
                p.act("save", &mut report);
            }
        }
    }
    assert_eq!(report.schedules, if seed.is_some() { 322 } else { 2338 });
    println!(
        "GENERATED schedules={} steps={} elapsed={:?} defects={:#?}",
        report.schedules,
        report.steps,
        started.elapsed(),
        report.defects
    );
    println!("NOT COMPARED {:?}", report.not_compared);
    report
}

#[test]
fn generated_asynchronous_schedules() {
    assert!(generated_report(None).clean());
}
#[test]
fn generated_schedules_refuse_each_shell_transition_mutation() {
    for seed in [
        Seed::Queue,
        Seed::ParallelPending,
        Seed::ParallelOlder,
        Seed::Revisit,
        Seed::CloseFailure,
        Seed::GateOrder,
        Seed::Cancellation,
        Seed::RequestUrl,
    ] {
        assert!(!resource_report(Some(seed)).clean());
    }
}

#[test]
fn an_unrelated_snapshot_mutation_on_a_law_exempted_schedule_fails() {
    let row = exact_explore_runner::known_findings()
        .unwrap()
        .into_iter()
        .find(|r| r.name == "refused-reply-consumed")
        .unwrap();
    let app = Fixture::from_id(row.schedule.scenario).unwrap();
    let p = Prepared::compile(app)
        .unwrap()
        .with_plan(diff::probes(Prepared::source(app)).unwrap());
    let mut report = Report::default();
    diff::replay::<ShellSubject<4>>(&p, &row.schedule, &mut report);
    assert!(!report.allowed.is_empty());
    assert!(report.defects.contains_key("unrelated/record"));
}

#[test]
fn commands_clock_boundary_and_early_then_mutations_fail_the_same_comparison() {
    for seed in [
        None,
        Some(Seed::Commands),
        Some(Seed::Clock),
        Some(Seed::Boundary),
    ] {
        let mut p = Pair::program_seed("component App\n  state n = 0\n  action mark\n    n = performanceNow()\n    copyText(\"copy\")\n  action ignore(v: number)\n    n = n + 1\n  view\n    text `${n}`\n", seed);
        let mut report = Report::default();
        p.check(
            &mut report,
            Verdict::Accepted,
            Verdict::Accepted,
            vec![],
            None,
        );
        p.shell.0.advance_clock(100.0).unwrap();
        p.runner.advance(100.0).unwrap();
        p.act("mark", &mut report);
        let a = if p.shell.act("ignore", vec![Value::Number(f64::NAN)]).is_ok() {
            Verdict::Accepted
        } else {
            Verdict::CommitRefused
        };
        let b = if p
            .runner
            .act("ignore", vec![Value::Number(f64::NAN)])
            .is_ok()
        {
            Verdict::Accepted
        } else {
            Verdict::CommitRefused
        };
        p.check(&mut report, a, b, vec![], None);
        assert_eq!(report.clean(), seed.is_none());
    }
    for seed in [None, Some(Seed::EarlyThen)] {
        let mut p = Pair::program_seed(include_str!("../apps/differential.contract"), seed);
        let mut report = Report::default();
        p.check(
            &mut report,
            Verdict::Accepted,
            Verdict::Accepted,
            vec![],
            None,
        );
        p.act("save", &mut report);
        p.defer_land = true;
        p.reply(3, 200, r#"{"value":2,"note":"ok"}"#, &mut report);
        assert_eq!(report.clean(), seed.is_none());
    }
}

#[test]
fn generated_reply_outcome_and_continuation_seeds_are_refused() {
    for seed in [Seed::ReplyOutcome, Seed::ThenDrain] {
        assert!(!generated_report(Some(seed)).clean());
    }
}

fn refusal(error: Option<&str>) -> String {
    match error {
        None => "accepted",
        Some(e)
            if e.contains("UnknownSource") || e.contains("bind source") || e.contains("Data {") =>
        {
            "ask"
        }
        Some(_) => "settlement",
    }
    .into()
}

fn branches(report: &mut Report, trace: Vec<String>) {
    report.reached.extend(trace.into_iter().filter_map(|line| {
        line.strip_prefix("ran branch ")
            .and_then(|s| s.strip_suffix(" ok"))
            .map(str::to_owned)
    }));
}
