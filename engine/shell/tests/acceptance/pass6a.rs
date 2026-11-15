//! The strict test stays red; the awaited test rejects an obsolete or missing entry.
use super::differential::Pair;
use super::*;
use exact_explore_runner::differential::{self as diff, Report, Snapshot};

pub(super) struct Case {
    pub(super) name: String,
    pub(super) report: Report,
}
impl Case {
    pub(super) fn new(name: String) -> Self {
        Self {
            name,
            report: Report {
                schedules: 1,
                ..Report::default()
            },
        }
    }
    pub(super) fn pair(&mut self, source: &str) -> Pair {
        self.pair_seed(source, None)
    }
    pub(super) fn pair_seed(&mut self, source: &str, seed: Option<Seed>) -> Pair {
        let mut p = Pair::program_seed(source, seed);
        p.history = self.name.clone();
        p.defer_land = true;
        p.check(
            &mut self.report,
            p.boot_verdict,
            Verdict::Accepted,
            vec![],
            None,
        );
        p
    }
}

fn membership(cases: &mut Vec<Case>) {
    for later in [false, true] {
        for depart in [false, true] {
            for refuse in [false, true] {
                let source = include_str!("../apps/membership.contract")
                    .replace(
                        "FILTER",
                        if depart {
                            "not pending(trigger)"
                        } else {
                            "true"
                        },
                    )
                    .replace("DIVISOR", if refuse { "0" } else { "1" });
                let source = if later {
                    source
                } else {
                    source.replace("  resource trigger = read(9) when open as shape number\n", "")
                        .replace("  resource members", "  resource trigger = read(9) when open as shape number\n  resource members")
                };
                let mut c = Case::new(format!(
                    "membership/later={later}/depart={depart}/refuse={refuse}"
                ));
                let mut p = c.pair(&source);
                p.act("change", &mut c.report);
                cases.push(c);
            }
        }
    }
}

fn ask_failures(cases: &mut Vec<Case>) {
    for successor in [false, true] {
        for refresh in [false, true] {
            for other in [false, true] {
                for trap in [false, true] {
                    let source = include_str!("../apps/failed-ask.contract")
                        .replace("REFRESH", if refresh { " refreshes rows" } else { "" })
                        .replace(
                            "SUCCESSOR",
                            if successor {
                                "    send q0 = read(20)"
                            } else {
                                ""
                            },
                        )
                        .replace("OTHER", if other { "    send q1 = read(21)" } else { "" })
                        .replace("TRAP", if trap { "1 / 0" } else { "1" });
                    let mut c = Case::new(format!("failed-ask/successor={successor}/refresh={refresh}/other={other}/trap={trap}"));
                    let mut p = c.pair(&source);
                    p.act("start", &mut c.report);
                    p.act("wait", &mut c.report);
                    // rows is a resource at boot, then q0 and q1 are issued.
                    p.reply(1, 200, "1", &mut c.report);
                    p.reply(2, 200, "1", &mut c.report);
                    p.act("arm", &mut c.report);
                    p.land(&mut c.report);
                    p.land(&mut c.report);
                    cases.push(c);
                }
            }
        }
    }
}

fn arrival(cases: &mut Vec<Case>) {
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        for step in [0.0, 7.0] {
            let mut c = Case::new(format!("heads/order={order:?}/step={step}"));
            let mut p = c.pair(include_str!("../apps/heads.contract"));
            p.act("start", &mut c.report);
            p.act("wait", &mut c.report);
            for (rank, i) in order.into_iter().enumerate() {
                let at = rank as f64 * step;
                p.shell.0.advance_clock(at - p.shell.0.clock).unwrap();
                p.runner.set_live_clock(Some(Box::new(move || at)));
                p.reply(i, 200, "1", &mut c.report);
            }
            // Continuations emit a request too: their interleaving with heads is observable.
            p.land(&mut c.report);
            p.land(&mut c.report);
            cases.push(c);
        }
    }
}

fn demand(cases: &mut Vec<Case>) {
    demand_seed(cases, None);
}
fn demand_seed(cases: &mut Vec<Case>, seed: Option<Seed>) {
    use exact_explore_runner::{differential::Observed, Subject};
    for target in [0, 1] {
        for reverse in [false, true] {
            let source = include_str!("../../../../explore-runner/programs/queue-head.contract")
                .replace("TARGET", &target.to_string());
            let mut c = Case::new(format!("stalled-demand/target={target}/reverse={reverse}"));
            let mut subjects = [
                source.clone(),
                source.replace("  derive guard", "  derive unread = 1 / 0\n  derive guard"),
            ]
            .map(|source| {
                let plan = diff::probes(&source).unwrap();
                let prepared = exact_explore_runner::Prepared::compile(
                    exact_model::fixtures::Fixture::Counter,
                )
                .unwrap()
                .with_plan(plan);
                super::explorer::ShellSubject::<0>::prepared(&prepared, None)
            });
            subjects[1].0.seed = seed;
            let mut caps = [vec![], vec![]];
            for operation in [
                "boot", "save", "save", "reply0", "reply1", "poison", "stall", "land", "noop",
                "land", "repair", "land",
            ] {
                let mut observations = vec![];
                for (j, p) in subjects.iter_mut().enumerate() {
                    let verdict = match operation {
                        "boot" => p.0.turns.last().unwrap().verdict,
                        "stall" | "land" => p.0.land(),
                        "reply0" | "reply1" => {
                            let i = usize::from(operation == "reply1") ^ usize::from(reverse);
                            p.0.deliver(
                                &caps[j][i],
                                Reply::Response {
                                    status: 500,
                                    headers: vec![],
                                    body: b"failed".to_vec(),
                                },
                            )
                        }
                        name => {
                            if p.act(name, vec![]).is_ok() {
                                Verdict::Accepted
                            } else {
                                Verdict::CommitRefused
                            }
                        }
                    };
                    // Inspect evaluations before the observation itself reads any derive.
                    let unread =
                        p.0.observed_reads
                            .borrow()
                            .iter()
                            .filter(|n| n.as_str() == "unread")
                            .count();
                    let mut out = p.snapshot(&p.0.plan);
                    out.remove("derive/unread");
                    out.insert("unread-evaluations".into(), unread.to_string());
                    out.insert("verdict".into(), format!("{verdict:?}"));
                    out.insert("queues".into(), format!("{:?}", p.0.state.waiting));
                    out.insert(
                        "pending".into(),
                        format!("{:?}", p.0.state.pending_mutations),
                    );
                    out.insert(
                        "reads".into(),
                        format!("{:?}", p.0.turns.last().unwrap().reads),
                    );
                    let work = p.0.take_work();
                    out.insert(
                        "released".into(),
                        format!(
                            "{:?}",
                            work.iter()
                                .map(|w| (&w.method, &w.url, &w.headers, &w.body))
                                .collect::<Vec<_>>()
                        ),
                    );
                    caps[j].extend(work.into_iter().map(|w| w.capability));
                    observations.push(out);
                }
                c.report.steps += 1;
                c.report.compare(
                    &observations[1],
                    &observations[0],
                    &format!("{}\n{operation}", c.name),
                    &[],
                );
            }
            assert!(caps[0].len() > 2, "repair must release stalled work");
            cases.push(c);
        }
    }
}

fn empty_commit(cases: &mut Vec<Case>) {
    let mut c = Case::new("retained-kernel/empty-document-commit".into());
    let mut s = Shell::new(&app("reply"), 1).unwrap();
    s.open("/").unwrap();
    let work = s.take_work().remove(0);
    let before = s.checkpoint_fingerprint().unwrap();
    s.seed = Some(Seed::KernelEmptyCommit);
    assert_eq!(
        s.deliver(&work.capability, reply(0)),
        Verdict::CommitRefused
    );
    c.report.steps += 1;
    // This is a mutation of retained state, through the same refused-turn path.
    c.report.compare(
        &Snapshot::from([(
            "seed-detected".into(),
            (before != s.checkpoint_fingerprint().unwrap()).to_string(),
        )]),
        &Snapshot::from([("seed-detected".into(), "true".into())]),
        &c.name,
        &[],
    );
    let mut clean = Shell::new(&app("reply"), 1).unwrap();
    clean.open("/").unwrap();
    let work = clean.take_work().remove(0);
    assert_eq!(
        clean.deliver(&work.capability, reply(0)),
        Verdict::CommitRefused
    );
    clean.post(Event::Back);
    assert_eq!(
        clean.run(),
        Verdict::Accepted,
        "the executor must recover without a preinstalled commit"
    );
    cases.push(c);
}

pub(super) fn product() -> Vec<Case> {
    let mut cases = vec![];
    super::pass6b::widen(&mut cases);
    super::pass6c::findings(&mut cases);
    membership(&mut cases);
    ask_failures(&mut cases);
    arrival(&mut cases);
    demand(&mut cases);
    empty_commit(&mut cases);
    cases.extend(
        super::instances::cases(0)
            .into_iter()
            .map(|(name, report)| Case { name, report }),
    );
    assert_eq!(
        cases.len(),
        110,
        "the qualified product retains every schedule"
    );
    cases
}

fn awaited(cases: &[Case]) {
    let rows: serde_json::Value = serde_json::from_str(include_str!("../awaited.json")).unwrap();
    awaited_rows(cases, rows.as_array().unwrap());
}
fn awaited_rows(cases: &[Case], rows: &[serde_json::Value]) {
    let mut failures = vec![];
    let mut names = std::collections::BTreeSet::new();
    for row in rows {
        let name = row["schedule"].as_str().unwrap();
        assert!(names.insert(name), "duplicate awaited schedule {name}");
        let Some(c) = cases.iter().find(|c| c.name == name) else {
            failures.push(format!("awaited schedule is not generated: {name}"));
            continue;
        };
        if c.report.clean() {
            failures.push(format!("{name}: a passing awaited entry must be removed"));
        }
        let fields = row["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap())
            .collect::<Vec<_>>();
        let actual = c
            .report
            .defects
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>();
        if row["diagnostics"] != serde_json::to_value(&c.report.defects).unwrap() {
            failures.push(format!(
                "{name}: wrong diagnostic: expected {}; observed {:?}",
                row["diagnostics"], c.report.defects
            ));
        }
        if fields != actual {
            failures.push(format!("{name}: expected awaited {fields:?}, observed {actual:?}; a passing entry must be removed"));
        }
    }
    for c in cases {
        if !c.report.clean() && !names.contains(c.name.as_str()) {
            failures.push(format!(
                "unlisted divergence: {}: {:?}",
                c.name, c.report.defects
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
#[test]
fn pass6a_awaited_list_matches_the_generated_failures() {
    let cases = product();
    println!(
        "PRODUCT schedules={} steps={}",
        cases.len(),
        cases.iter().map(|c| c.report.steps).sum::<usize>()
    );
    awaited(&cases);
}

// The awaited check blocks landing; this strict oracle waits for every listed cause.
#[test]
#[ignore = "awaits the listed source-failure and reconciliation obligations"]
fn generated_product_waits_for_all_awaited_causes() {
    let started = std::time::Instant::now();
    let cases = product();
    let rows = cases.iter().filter(|c| !c.report.clean()).map(|c| serde_json::json!({"schedule": c.name, "fields": c.report.defects.keys().collect::<Vec<_>>(), "diagnostics": c.report.defects })).collect::<Vec<_>>();
    println!("AWAITED_JSON {}", serde_json::to_string(&rows).unwrap());
    println!(
        "PRODUCT schedules={} steps={} elapsed={:?}",
        cases.len(),
        cases.iter().map(|c| c.report.steps).sum::<usize>(),
        started.elapsed()
    );
    for c in &cases {
        println!("BRANCHES {} | {:?}", c.name, c.report.reached);
    }
    awaited(&cases);
    let mut failures = vec![];
    for c in &cases {
        if !c.report.clean() {
            println!(
                "AWAIT {} | {:?}",
                c.name,
                c.report.defects.keys().collect::<Vec<_>>()
            );
            failures.push(format!("{}: {:#?}", c.name, c.report.defects));
        }
    }
    println!(
        "PASS6A schedules={} steps={} elapsed={:?}",
        cases.len(),
        cases.iter().map(|c| c.report.steps).sum::<usize>(),
        started.elapsed()
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn pass6a_awaited_list_refuses_obsolete_missing_and_unlisted_failures() {
    let mut failed = Case::new("failure".into());
    failed
        .report
        .defects
        .insert("field".into(), (1, "seed".into()));
    let mut cases = vec![failed, Case::new("control".into())];
    let rows = vec![
        serde_json::json!({"schedule":"failure", "fields":["field"], "diagnostics":{"field":[1,"seed"]}}),
    ];
    awaited_rows(&cases, &rows);
    let defects = std::mem::take(&mut cases[0].report.defects);
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| awaited_rows(&cases, &rows)))
            .is_err()
    );
    cases[0]
        .report
        .defects
        .insert("field".into(), (1, "wrong reason".into()));
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| awaited_rows(&cases, &rows)))
            .is_err()
    );
    cases[0].report.defects = defects;
    let case = cases.remove(0);
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| awaited_rows(&cases, &rows)))
            .is_err()
    );
    cases.push(case);
    cases[0]
        .report
        .defects
        .insert("unlisted-field".into(), (1, "seed".into()));
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| awaited_rows(&cases, &rows)))
            .is_err()
    );
}
#[test]
fn unread_basis_mutation_is_rejected_with_queue_progress_held() {
    let mut baseline = vec![];
    demand(&mut baseline);
    assert!(baseline.iter().all(|c| c.report.clean()));
    let mut seeded = vec![];
    demand_seed(&mut seeded, Some(Seed::UnreadBasis));
    assert!(seeded
        .iter()
        .all(|c| c.report.defects.contains_key("unread-evaluations")));
}
