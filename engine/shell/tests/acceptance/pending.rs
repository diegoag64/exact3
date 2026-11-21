use super::differential::Pair;
use super::*;
use exact_explore_runner::differential::{self as diff, Report, Snapshot};

fn compare_reads(shell: &Shell, name: &str, report: &mut Report) {
    report.steps += 1;
    report.compare(
        &Snapshot::from([(
            "reads".into(),
            format!("{:?}", shell.turns.last().unwrap().reads),
        )]),
        &Snapshot::from([(
            "reads".into(),
            format!("{:?}", shell.observed_reads.borrow().reads),
        )]),
        name,
    );
}

fn clock_product(seed: Option<Seed>) -> Report {
    let mut report = Report::default();
    for step in [0.0, 7.0] {
        for reverse in [false, true] {
            for trap in [false, true] {
                let source = diff::mutation_program("queue", 2, trap, 1);
                let mut p = Pair::program_seed(&source, seed);
                p.history = format!("arrival/step={step}/reverse={reverse}/trap={trap}");
                report.schedules += 1;
                p.check(&mut report, p.boot_verdict, Verdict::Accepted, vec![], None);
                p.defer_land = true;
                p.act("save", &mut report);
                for i in 0..2 {
                    if i == 1 {
                        p.shell.0.advance_clock(step).unwrap();
                        p.runner.set_live_clock(Some(Box::new(move || step)));
                    }
                    p.reply(if reverse { 1 - i } else { i }, 200, "2", &mut report);
                    if seed == Some(Seed::Arrival) {
                        for (_, at) in p.shell.0.state.armed.values_mut() {
                            *at = 0.0;
                        }
                    }
                }
                p.land(&mut report);
                p.land(&mut report);
            }
        }
    }
    report
}

fn queue_product(seed: Option<Seed>) -> Report {
    let mut report = Report::default();
    for target in [0, 1] {
        for reverse in [false, true] {
            let source = include_str!("../../../../explore-runner/programs/queue-head.contract")
                .replace("TARGET", &target.to_string());
            let mut p = Pair::program_seed(&source, seed);
            p.history = format!("queue-head/target={target}/reverse={reverse}");
            report.schedules += 1;
            p.check(&mut report, p.boot_verdict, Verdict::Accepted, vec![], None);
            p.defer_land = true;
            p.act("save", &mut report);
            p.act("save", &mut report);
            for i in 0..2 {
                p.reply(if reverse { 1 - i } else { i }, 500, "failed", &mut report);
            }
            p.act("poison", &mut report);
            p.land(&mut report);
            p.land(&mut report);
            // A standing no-op must keep the failed basis stalled.
            p.act("noop", &mut report);
            p.land(&mut report);
            p.act("repair", &mut report);
            p.land(&mut report);
        }
    }
    report
}

fn demand_product(seed: Option<Seed>) -> Report {
    let mut report = Report::default();
    for open in [false, true] {
        for status in ["pending", "current", "failed"] {
            let source = include_str!("../../../../explore-runner/programs/pending.contract")
                .replace("OPEN", if open { "true" } else { "false" })
                .replace("STATUS", status);
            let plan = contract::compile(&source).unwrap();
            let mut shell = Shell::with_sources(plan, 1, Box::new(|_, _| unreachable!())).unwrap();
            shell.state.memo.uncached = true;
            shell.seed = seed;
            let name = format!("nested/open={open}/status={status}");
            report.schedules += 1;
            shell.open("/").unwrap();
            compare_reads(&shell, &format!("{name}/retry"), &mut report);
            let verdict = shell.turn(Cause::Edit("refuse".into()), |me, state, _, router| {
                let id = me
                    .plan
                    .actions
                    .iter()
                    .position(|a| me.plan.str(a.name) == "refuse")
                    .unwrap();
                me.action(state, router, exact_plan::ActionsId(id as u32), &[], &[])
            });
            assert_eq!(verdict, Verdict::CommitRefused);
            compare_reads(&shell, &format!("{name}/refused-before-retry"), &mut report);
        }
    }
    report
}

fn checkpoint_product(seed: Option<Seed>) -> Report {
    let mut report = Report::default();
    let mut s = Shell::new(&app("reply"), 1).unwrap();
    s.open("/").unwrap();
    let work = s.take_work().remove(0);
    s.seed = seed;
    assert_eq!(
        s.deliver(&work.capability, reply(0)),
        Verdict::CommitRefused
    );
    // A refused reply leaves the shell as spending it alone would.
    let spent = super::transaction::spent_alone(
        &super::transaction::refusal(&s).unwrap(),
        &s.state.reply_epoch,
    );
    report.schedules += 1;
    report.steps += 1;
    report.compare(
        &Snapshot::from([(
            "checkpoint".into(),
            (spent == super::transaction::print(&s)).to_string(),
        )]),
        &Snapshot::from([("checkpoint".into(), "true".into())]),
        "retained-kernel/refused-reply",
    );
    report
}

#[test]
fn generated_pending_dimensions() {
    let started = std::time::Instant::now();
    let reports = [
        clock_product(None),
        queue_product(None),
        demand_product(None),
        checkpoint_product(None),
    ];
    for (name, report) in ["arrival", "queue-head", "nested", "retained-kernel"]
        .into_iter()
        .zip(&reports)
    {
        println!("PENDING {name}: {report:#?}");
    }
    println!(
        "PENDING total schedules={} steps={} elapsed={:?}",
        reports.iter().map(|r| r.schedules).sum::<usize>(),
        reports.iter().map(|r| r.steps).sum::<usize>(),
        started.elapsed()
    );
    assert!(reports.iter().all(Report::clean));
}

#[test]
fn seeded_kernel_retention_is_rejected() {
    assert!(checkpoint_product(None).clean());
    for seed in [Seed::KernelScale, Seed::KernelSlot, Seed::KernelEmptyCommit] {
        assert!(!checkpoint_product(Some(seed)).clean());
    }
}

#[test]
fn seeded_pending_transitions_are_rejected() {
    assert!(!clock_product(Some(Seed::Arrival)).clean());
    assert!(!queue_product(Some(Seed::QueueStop)).clean());
    assert!(!demand_product(Some(Seed::NestedTrace)).clean());
}

#[test]
fn a_refused_queue_ask_drops_its_head_and_runs_the_other_queue() {
    let source = include_str!("../../../../explore-runner/programs/queue-ask.contract");
    let mut report = Report::default();
    let mut p = Pair::program(source);
    p.history = "queue-head/ask-refusal".into();
    p.check(&mut report, p.boot_verdict, Verdict::Accepted, vec![], None);
    p.defer_land = true;
    p.act("save", &mut report);
    p.act("wait", &mut report);
    p.reply(0, 200, "2", &mut report);
    p.reply(1, 200, "2", &mut report);
    p.land(&mut report);
    p.land(&mut report);
    assert!(report.clean(), "{report:#?}");
    assert!(p.shell.0.state.stalled.is_empty());
    assert_eq!(p.shell.0.observed_queues(), [0, 0]);
}
