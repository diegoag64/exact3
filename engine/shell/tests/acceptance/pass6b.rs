//! Additional coordinates of the same lockstep product.
use super::pass6a::Case;
use super::*;

fn clock(p: &mut differential::Pair, at: f64) {
    p.shell.0.advance_clock(at - p.shell.0.clock).unwrap();
    p.runner.set_live_clock(Some(Box::new(move || at)));
}

pub(super) fn widen(cases: &mut Vec<Case>) {
    widen_seed(cases, None);
}
fn widen_seed(cases: &mut Vec<Case>, seed: Option<Seed>) {
    for later in [false, true] {
        for refuse in [false, true] {
            let source = include_str!("../apps/membership.contract")
                .replace("[1].filter", "[1, 2].filter")
                .replace("FILTER", "not pending(trigger) or x == 1")
                .replace("DIVISOR", if refuse { "0" } else { "1" });
            let source = if later {
                source
            } else {
                source.replace("  resource trigger = read(9) when open as shape number\n", "")
                    .replace("  resource members", "  resource trigger = read(9) when open as shape number\n  resource members")
            };
            let mut c = Case::new(format!("membership/staying/later={later}/refuse={refuse}"));
            let mut p = c.pair_seed(&source, seed);
            p.act("change", &mut c.report);
            cases.push(c);
        }
    }
    for duplicates in [false, true] {
        for reverse in [false, true] {
            let source = FAMILY.replace(
                "INITIAL",
                if reverse {
                    "[Item(key=1,arg=20), Item(key=1,arg=10), Item(key=2,arg=30)]"
                } else {
                    "[Item(key=1,arg=10), Item(key=1,arg=20), Item(key=2,arg=30)]"
                },
            );
            let source = if duplicates {
                source
            } else {
                source.replace("Item(key=1,arg=20), ", "").replace(
                    "Item(key=2,arg=30), Item(key=1,arg=20), Item(key=1,arg=10)",
                    "Item(key=2,arg=30), Item(key=1,arg=10)",
                )
            };
            for failed in [false, true] {
                let mut c = Case::new(format!(
                    "family/repeated={duplicates}/reverse={reverse}/failed={failed}"
                ));
                let mut p = c.pair_seed(&source, seed);
                for i in if reverse { [1, 0] } else { [0, 1] } {
                    p.reply(
                        i,
                        if failed { 0 } else { 200 },
                        if failed {
                            if i == 0 {
                                "first failure"
                            } else {
                                "second failure"
                            }
                        } else {
                            "7"
                        },
                        &mut c.report,
                    );
                }
                p.act("reverse", &mut c.report);
                p.act("remove", &mut c.report);
                cases.push(c);
            }
        }
    }
    for mode in ["own-release", "self-send", "two-then", "tie"] {
        let source = match mode {
            "own-release" => include_str!("../apps/heads.contract")
                .replace(
                    "mutation q0 as shape number queue",
                    "mutation q0 as shape number queue then finish",
                )
                .replace(
                    "mutation done as shape number then finish",
                    "mutation done as shape number",
                )
                .replace(
                    "    send marker = read(12)",
                    if mode == "self-send" {
                        "    send q0 = read(99)"
                    } else {
                        "    send marker = read(12)"
                    },
                ),
            "self-send" => include_str!("../apps/heads.contract")
                .replace("    send marker = read(12)", "    send q0 = read(99)"),
            _ => include_str!("../apps/heads.contract")
                .replace(
                    "mutation q1 as shape number queue",
                    "mutation q1 as shape number queue then last",
                )
                .replace(
                    "  view\n",
                    "  action last\n    send marker = read(13)\n  view\n",
                ),
        };
        let mut c = Case::new(format!("heads/{mode}"));
        let mut p = if mode == "self-send" {
            // Source admission refuses a self-send. Rewire the delivered plan's
            // continuation to exercise queue admission independently of that guard.
            let mut plan = diff::probes(&source).unwrap();
            plan.mutations[0].then = plan.mutations[2].then.take();
            let mut p = differential::Pair::plan_seed(plan, seed);
            p.history = c.name.clone();
            p.defer_land = true;
            p.check(
                &mut c.report,
                p.boot_verdict,
                Verdict::Accepted,
                vec![],
                None,
            );
            p
        } else {
            c.pair_seed(&source, seed)
        };
        p.act("start", &mut c.report);
        p.act("wait", &mut c.report);
        let events = match mode {
            "own-release" | "self-send" => [(0, 0.), (1, 7.), (2, 14.)],
            "two-then" => [(2, 0.), (0, 7.), (1, 14.)],
            _ => [(0, 0.), (2, 7.), (1, 7.)],
        };
        for (i, at) in events {
            clock(&mut p, at);
            p.reply(i, 200, "1", &mut c.report);
        }
        clock(&mut p, 14.);
        p.land(&mut c.report);
        p.land(&mut c.report);
        cases.push(c);
    }
    for successor in [false, true] {
        for open in [false, true] {
            let source = include_str!("../apps/failed-ask.contract")
                .replace("REFRESH", " refreshes rows")
                .replace(
                    "mutation q1 as shape number queue",
                    "mutation q1 as shape number queue refreshes rows",
                )
                .replace(
                    "  state armed",
                    &format!("  state open = {open}\n  state n = 20\n  state armed"),
                )
                .replace(
                    "resource rows = read(9) as",
                    "resource rows = read(9) when open as",
                )
                .replace(
                    "SUCCESSOR",
                    if successor {
                        "    send q0 = read(n)"
                    } else {
                        ""
                    },
                )
                .replace("OTHER", "    send q1 = read(21)")
                .replace("TRAP", "1")
                .replace("    armed = true", "    armed = true\n    n = 88");
            let mut c = Case::new(format!(
                "failed-ask/timed/successor={successor}/open={open}"
            ));
            let mut p = c.pair_seed(&source, seed);
            p.act("start", &mut c.report);
            p.act("wait", &mut c.report);
            let offset = usize::from(open);
            clock(&mut p, 0.);
            p.reply(offset + 1, 200, "1", &mut c.report);
            clock(&mut p, 7.);
            p.reply(offset, 200, "1", &mut c.report);
            p.act("arm", &mut c.report);
            p.land(&mut c.report);
            p.land(&mut c.report);
            cases.push(c);
        }
    }
    for reverse in [false, true] {
        let mut c = Case::new(format!("refresh/shared/reverse={reverse}"));
        let mut p = c.pair_seed(SHARED, seed);
        p.act("start", &mut c.report);
        p.reply(if reverse { 2 } else { 1 }, 500, "first", &mut c.report);
        p.reply(if reverse { 1 } else { 2 }, 200, "2", &mut c.report);
        cases.push(c);
    }
    for derive in [false, true] {
        let source = include_str!("../../../../explore-runner/programs/queue-head.contract")
            .replace("TARGET", "0")
            .replace(
                "  state blocked",
                "  resource unrelated = read(99) as shape number\n  state blocked",
            )
            .replace(
                "  derive guard",
                if derive {
                    "  derive changed = pending(unrelated) ? 0 : 1\n  derive guard"
                } else {
                    "  derive guard"
                },
            );
        let source = if derive {
            source.replace("text `${guard}`", "text `${guard}:${changed}`")
        } else {
            source
        };
        let mut c = Case::new(format!("stall/non-slot/derive={derive}"));
        let mut p = differential::Pair::plan_seed(contract::compile(&source).unwrap(), seed);
        p.history = c.name.clone();
        p.defer_land = true;
        p.check(
            &mut c.report,
            p.boot_verdict,
            Verdict::Accepted,
            vec![],
            None,
        );
        p.act("save", &mut c.report);
        p.act("save", &mut c.report);
        p.reply(1, 500, "failed", &mut c.report);
        p.reply(2, 500, "failed", &mut c.report);
        p.act("poison", &mut c.report);
        p.land(&mut c.report);
        p.reply(0, if derive { 500 } else { 200 }, "9", &mut c.report);
        p.land(&mut c.report);
        p.act("repair", &mut c.report);
        p.land(&mut c.report);
        cases.push(c);
    }
    land_record(cases, seed);
    structured(cases);
    commit_bodies(cases);
}

const FAMILY: &str = r#"shape Item
  key: number
  arg: number
source read(id: number) as shape number
  url "https://example.test/read/{id}"
  header "X-Shape" "family"
component App
  state ids = INITIAL
  resource family = read(x.arg) for x in ids key=x.key as shape number
  action reverse
    ids = [Item(key=2,arg=30), Item(key=1,arg=20), Item(key=1,arg=10)]
  action remove
    ids = [Item(key=1,arg=10)]
  view
    text `${family.length}:${pending(family)}`
"#;
const SHARED: &str = r#"source read(id: number) as shape number
  url "https://example.test/read/{id}"
component App
  resource rows = read(9) as shape number
  mutation q0 as shape number queue refreshes rows
  mutation q1 as shape number queue refreshes rows
  action start
    send q0 = read(0)
    send q1 = read(1)
  view
    text `${rows}:${pending(q0)}:${pending(q1)}`
"#;

fn commit_bodies(cases: &mut Vec<Case>) {
    let mut c = Case::new("retained-kernel/document-body".into());
    let mut s = Shell::new(&app("reply"), 1).unwrap();
    s.open("/").unwrap();
    s.kernel.begin_document_commit(0, 900, &[], None).unwrap();
    let empty = s.checkpoint_fingerprint().unwrap();
    // Changing only the batch defeats an observer of the Option discriminant.
    s.kernel.finish_document_commit().unwrap();
    s.kernel.begin_document_commit(0, 901, &[], None).unwrap();
    let batch = s.checkpoint_fingerprint().unwrap();
    // A rejected continuation changes only the retained failed flag.
    assert!(s
        .kernel
        .continue_document_commit(&[exact_kernel::Op::DestroyView { id: u32::MAX }])
        .is_err());
    let failed = s.checkpoint_fingerprint().unwrap();
    c.report.steps += 2;
    for (field, changed) in [
        ("commit-batch", empty != batch),
        ("commit-failed", batch != failed),
    ] {
        c.report.compare(
            &diff::Snapshot::from([(field.into(), changed.to_string())]),
            &diff::Snapshot::from([(field.into(), "true".into())]),
            &c.name,
            &[],
        );
    }
    cases.push(c);
}
use exact_explore_runner::differential as diff;

const STRUCTURED_MESSAGE: &str = "structured refusal";
struct Structured;
impl exact_runner::DataSource for Structured {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, exact_runner::DataError> {
        assert_eq!(source, "reject");
        Err(exact_runner::DataError::Failed(
            exact_runner::failure::FailureCode::Refused,
            STRUCTURED_MESSAGE.into(),
            "fixture".into(),
        ))
    }
}
fn structured(cases: &mut Vec<Case>) {
    use exact_explore_runner::{differential::Observed, Subject};
    for successor in [false, true] {
        let source = format!(
            r#"source read(id: number) as shape number
  url "https://example.test/read/{{id}}"
component App
  mutation q as shape number queue
  action start
    send q = read(0)
  action wait
    send q = reject()
{}
  view
    text `${{pending(q)}}:${{failed(q)}}`
"#,
            if successor {
                "    send q = read(2)"
            } else {
                ""
            }
        );
        let plan = diff::probes(&source).unwrap();
        let prepared =
            exact_explore_runner::Prepared::compile(exact_model::fixtures::Fixture::Counter)
                .unwrap()
                .with_plan(plan.clone());
        let mut shell = super::explorer::ShellSubject::<0>::prepared(&prepared, None);
        let mut runner = exact_runner::Runner::boot(
            plan.clone(),
            Structured,
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        // Both bindings return the same fixture failure. The shell callback can
        // carry its message only; the runner carries its structured code and reason.
        shell.0.sources = Box::new(|name, _| {
            assert_eq!(name, "reject");
            Err(STRUCTURED_MESSAGE.into())
        });
        let mut c = Case::new(format!("structured/successor={successor}"));
        shell.act("start", vec![]).unwrap();
        runner.act("start", vec![]).unwrap();
        let cap = shell.0.take_work().remove(0).capability;
        let ticket = runner.take_requests().remove(0).ticket;
        shell.act("wait", vec![]).unwrap();
        runner.act("wait", vec![]).unwrap();
        shell.0.deliver(
            &cap,
            Reply::Response {
                status: 200,
                headers: vec![],
                body: b"1".to_vec(),
            },
        );
        runner
            .fulfill(
                ticket,
                exact_runner::Outcome::Response(exact_runner::Response {
                    status: 200,
                    headers: vec![],
                    body: b"1".to_vec(),
                }),
            )
            .unwrap();
        for _ in 0..2 {
            let av = shell.0.land();
            let (advanced, trace) = runner.trace_queue_branches(|r| r.land_then());
            c.report.reached.extend(trace.into_iter().filter_map(|s| {
                s.strip_prefix("ran branch ")
                    .and_then(|s| s.strip_suffix(" ok"))
                    .map(str::to_owned)
            }));
            let mut left = shell.snapshot(&plan);
            let mut right = diff::snapshot(&plan, runner.kernel(), |kind, name| match kind {
                "slot" => runner.slot(name).cloned(),
                "derive" => runner.derive(name).cloned(),
                _ => runner.resource(name).cloned(),
            });
            left.insert("verdict".into(), format!("{av:?}"));
            right.insert(
                "verdict".into(),
                format!(
                    "{:?}",
                    if advanced.error.is_none() {
                        Verdict::Accepted
                    } else {
                        Verdict::CommitRefused
                    }
                ),
            );
            left.insert(
                "queue".into(),
                format!(
                    "{:?}",
                    (
                        shell.0.state.waiting.clone(),
                        shell.0.state.pending_mutations.clone()
                    )
                ),
            );
            right.insert("queue".into(), format!("{:?}", runner.queue_observation()));
            left.insert(
                "released".into(),
                format!(
                    "{:?}",
                    shell
                        .0
                        .take_work()
                        .iter()
                        .map(|w| (&w.method, &w.url, &w.headers, &w.body))
                        .collect::<Vec<_>>()
                ),
            );
            right.insert(
                "released".into(),
                format!(
                    "{:?}",
                    runner
                        .take_requests()
                        .iter()
                        .map(|w| (
                            &w.request.method,
                            &w.request.url,
                            &w.request.headers,
                            &w.request.body
                        ))
                        .collect::<Vec<_>>()
                ),
            );
            c.report.steps += 1;
            c.report.compare(&left, &right, &c.name, &[]);
        }
        cases.push(c);
    }
}

fn branch_failures(table: &str, cases: &[Case]) -> Vec<String> {
    let mut failures = vec![];
    for line in table.lines().filter(|l| l.starts_with("| `")) {
        let columns = line.split('|').map(str::trim).collect::<Vec<_>>();
        let branch = columns[1].trim_matches('`');
        let name = columns[2].trim_matches('`');
        if name == "unreached" {
            continue;
        }
        if !cases
            .iter()
            .any(|c| c.name == name && c.report.reached.contains(branch))
        {
            failures.push(format!("{name} does not execute {branch}"));
        }
    }
    failures
}
#[test]
fn branch_table_is_executed() {
    let cases = super::pass6a::product();
    let table = include_str!("../queue-branches.md");
    assert!(
        branch_failures(table, &cases).is_empty(),
        "{:?}",
        branch_failures(table, &cases)
    );
    let seeded = table.replacen(
        "`heads/own-release`",
        "`membership/staying/later=false/refuse=false`",
        1,
    );
    assert!(!branch_failures(&seeded, &cases).is_empty());
}

#[test]
fn seeded_queue_and_member_rules_add_their_named_mismatch() {
    let mut baseline = vec![];
    widen(&mut baseline);
    for (seed, schedule, field) in [
        (
            Seed::MemberEarly,
            "membership/staying/later=true/refuse=true",
            "verdict",
        ),
        (Seed::HeadTime, "heads/own-release", "released"),
        (Seed::DrainThen, "heads/two-then", "released"),
        (
            Seed::LateQueueArgument,
            "failed-ask/timed/successor=true/open=false",
            "released",
        ),
        (
            Seed::RefreshEarly,
            "refresh/shared/reverse=false",
            "released",
        ),
    ] {
        let mut cases = vec![];
        widen_seed(&mut cases, Some(seed));
        let report = &cases.iter().find(|c| c.name == schedule).unwrap().report;
        let base = &baseline.iter().find(|c| c.name == schedule).unwrap().report;
        assert!(
            report.defects.get(field).map_or(0, |r| r.0)
                > base.defects.get(field).map_or(0, |r| r.0),
            "{schedule} must add {field}: {report:?}"
        );
    }
}

#[test]
fn branch_observation_preserves_the_semantic_commit_trace() {
    let mut c = Case::new("trace-isolation".into());
    let mut p = c.pair(include_str!("../apps/heads.contract"));
    p.act("start", &mut c.report);
    p.act("wait", &mut c.report);
    p.reply(0, 200, "1", &mut c.report);
    let (_, trace) = p.runner.trace_commits(|r| r.land_then());
    assert!(
        !trace.iter().any(|l| l.starts_with("ran branch ")),
        "semantic trace changed: {trace:?}"
    );
}

const LAND_RECORD: &str = r#"source read() as shape number
  url "https://example.test/read"
component App
  state n = 0
  mutation q as shape number then finish
  action start
    send q = read()
  action finish
    n = n + 1
  view
    text `${n}`
"#;
fn land_record(cases: &mut Vec<Case>, seed: Option<Seed>) {
    let source = LAND_RECORD;
    let path = app("rows");
    let (plan, map) = contract::compile_path_source_mapped(&path, source).unwrap();
    let table = map
        .development_table(&plan.encode(), path.parent().unwrap())
        .unwrap();
    let mut c = Case::new("records/individual-land-turn".into());
    let mut p = differential::Pair::plan_seed(plan, seed);
    p.shell.0.development_sites(&table).unwrap();
    p.shell.0.observed_reads.borrow_mut().enabled = true;
    p.shell.0.observed_reads.borrow_mut().fixture = Some(source.into());
    p.history = c.name.clone();
    p.defer_land = true;
    p.check(
        &mut c.report,
        p.boot_verdict,
        Verdict::Accepted,
        vec![],
        None,
    );
    p.act("start", &mut c.report);
    p.reply(0, 200, "1", &mut c.report);
    let before = p.shell.0.turns.len();
    p.land(&mut c.report);
    assert_eq!(p.shell.0.turns.len(), before + 1);
    assert_eq!(p.shell.0.turns(before as u64).len(), 1);
    cases.push(c);
}
#[test]
fn an_omitted_write_in_an_individual_land_turn_is_rejected() {
    let mut cases = vec![];
    land_record(&mut cases, None);
    assert!(cases[0].report.clean(), "{:?}", cases[0].report);
    let mut seeded = vec![];
    land_record(&mut seeded, Some(Seed::DropRootRecord));
    assert!(seeded[0].report.defects.contains_key("root-writes"));
}
