use super::differential::Pair;
use super::*;
use exact_explore_runner::differential::{self as diff, Report};

impl Pair {
    pub(super) fn press_instance(&mut self, test: &str, leak: bool, report: &mut Report) {
        self.press_instance_row(test, 0, leak, report);
    }
    fn press_instance_row(&mut self, test: &str, ordinal: usize, leak: bool, report: &mut Report) {
        self.history
            .push_str(&format!("\npress {test} row={ordinal}"));
        let before = self.shell.0.checkpoint_fingerprint().unwrap();
        fn nth(kernel: &exact_kernel::Kernel, test: &str, ordinal: usize) -> Option<u32> {
            let mut stack = kernel.roots();
            stack.reverse();
            let mut found = vec![];
            while let Some(id) = stack.pop() {
                let n = kernel.node(id).unwrap();
                if n.props.str(PropId::TestId) == Some(test) {
                    found.push(id);
                }
                stack.extend(n.children().into_iter().rev());
            }
            found.get(ordinal).copied()
        }
        let a = nth(&self.shell.0.kernel, test, ordinal);
        let b = nth(self.runner.kernel(), test, ordinal);
        let (Some(a), Some(b)) = (a, b) else {
            report.compare(
                &diff::Snapshot::from([("mounted".into(), a.is_some().to_string())]),
                &diff::Snapshot::from([("mounted".into(), b.is_some().to_string())]),
                &self.history,
                &[],
            );
            return;
        };
        let av = if self.shell.0.seed == Some(Seed::WrongDuplicate) && ordinal == 0 {
            if let Some(other) = nth(&self.shell.0.kernel, test, 1) {
                // The causal input stays on the first row while the candidate
                // dispatch is seeded onto the other row with that same raw key.
                self.shell.0.turn(
                    Cause::Event(Event::Press { node: a }),
                    |me, state, tree, router| {
                        me.event(state, router, tree, &Event::Press { node: other })
                    },
                )
            } else {
                self.shell.0.post(Event::Press { node: a });
                self.shell.0.run()
            }
        } else {
            self.shell.0.post(Event::Press { node: a });
            self.shell.0.run()
        };
        let bv = if self.runner.dispatch(b, exact_runner::Event::Press).is_ok() {
            Verdict::Accepted
        } else {
            Verdict::CommitRefused
        };
        if av == Verdict::CommitRefused {
            if leak {
                self.row(test)
                    .borrow_mut()
                    .insert(self.owned_slot(), Value::Number(10.));
            }
            let kept = before == self.shell.0.checkpoint_fingerprint().unwrap();
            report.compare(
                &diff::Snapshot::from([("checkpoint".into(), kept.to_string())]),
                &diff::Snapshot::from([("checkpoint".into(), "true".into())]),
                &self.history,
                &[],
            );
        }
        self.check(report, av, bv, vec![], None);
    }
    fn owned_slot(&self) -> u32 {
        self.plan
            .slots
            .iter()
            .position(|s| s.owner.is_some())
            .unwrap() as u32
    }
    fn row(&self, test: &str) -> exact_runner::vm::RowSlots {
        let s = &self.shell.0;
        let id = s
            .kernel
            .find_first_by_test_id(test)
            .and_then(|k| s.kernel.node_by_key(k))
            .unwrap()
            .id;
        let (_, frames) = s
            .tree
            .as_ref()
            .unwrap()
            .find(id, |n| s.kernel.node(n).and_then(|n| n.parent), &mut 0)
            .unwrap();
        frames.into_iter().rev().find_map(|f| f.row).unwrap()
    }
}

pub(super) fn cases(seed: u8) -> Vec<(String, Report)> {
    let started = std::time::Instant::now();
    let mut cases = vec![];
    for count in 0..=2 {
        for resource in [false, true] {
            for reverse in [false, true] {
                for transition in ["reorder", "repeat", "drop"] {
                    let source = diff::instance_program(count, resource);
                    let path = app("rows");
                    let (plan, map) = contract::compile_path_source_mapped(&path, &source).unwrap();
                    let table = map
                        .development_table(&plan.encode(), path.parent().unwrap())
                        .unwrap();
                    let mut p = Pair::plan_seed(plan, None);
                    p.shell.0.development_sites(&table).unwrap();
                    p.shell.0.seed = match seed {
                        5 => Some(Seed::DropRootRecord),
                        6 => Some(Seed::DropInstanceRecord),
                        7 => Some(Seed::WrongRecordSite),
                        8 => Some(Seed::WrongDuplicate),
                        _ => None,
                    };
                    p.shell.0.observed_reads.borrow_mut().enabled = true;
                    p.shell.0.observed_reads.borrow_mut().fixture = Some(source.clone());
                    let mut report = Report::default();
                    p.history = format!(
                        "instances/{count}/resource={resource}/reverse={reverse}/{transition}"
                    );
                    report.schedules += 1;
                    if seed == 9 {
                        p.boot_verdict = Verdict::CommitRefused;
                    }
                    p.check(&mut report, p.boot_verdict, Verdict::Accepted, vec![], None);
                    if p.boot_verdict != Verdict::Accepted {
                        cases.push((p.history.clone(), report));
                        continue;
                    }
                    p.press_instance("bump-1", false, &mut report);
                    p.press_instance("bump-2", false, &mut report);
                    p.press_instance("bump2-1", false, &mut report);
                    p.press_instance("refuse-1", seed == 1, &mut report);
                    let old_row = (count > 0 && p.boot_verdict == Verdict::Accepted)
                        .then(|| p.row("bump-1").borrow().clone());
                    p.act(transition, &mut report);
                    if transition == "repeat" {
                        p.press_instance_row("bump-1", 1, false, &mut report);
                    }
                    if seed == 3
                        && p.boot_verdict == Verdict::Accepted
                        && count == 2
                        && transition == "reorder"
                    {
                        let a = p.row("bump-1");
                        let b = p.row("bump-2");
                        std::mem::swap(&mut *a.borrow_mut(), &mut *b.borrow_mut());
                    }
                    p.press_instance("bump-1", false, &mut report);
                    p.act("drop", &mut report);
                    p.act("mount", &mut report);
                    if seed == 4 {
                        if let Some(old) = old_row {
                            *p.row("bump-1").borrow_mut() = old;
                        }
                    }
                    let tickets = p.issued.len();
                    for i in if reverse {
                        (0..tickets).rev().collect::<Vec<_>>()
                    } else {
                        (0..tickets).collect()
                    } {
                        if seed == 2 {
                            let t = Shell::info(&p.issued[i].0).ticket;
                            p.shell.0.state.issued.get_mut(&t).unwrap().1 = Verdict::Queued;
                        }
                        p.reply(i, 200, "7", &mut report);
                    }
                    p.press_instance("bump-1", false, &mut report);
                    cases.push((p.history.lines().next().unwrap().to_owned(), report));
                }
            }
        }
    }
    assert_eq!(
        cases.len(),
        36,
        "every generated boot must retain its report"
    );
    println!(
        "INSTANCES schedules={} steps={} elapsed={:?}",
        cases.len(),
        cases.iter().map(|(_, r)| r.steps).sum::<usize>(),
        started.elapsed()
    );
    cases
}
fn instances(seed: u8) -> Report {
    let mut all = Report::default();
    for (_, report) in cases(seed) {
        all.schedules += report.schedules;
        all.steps += report.steps;
        for (field, (count, detail)) in report.defects {
            let row = all.defects.entry(field).or_insert((0, detail));
            row.0 += count;
        }
    }
    all
}
#[test]
fn generated_instance_schedules() {
    let report = instances(0);
    assert!(report.clean(), "{report:#?}");
}
#[test]
fn seeded_instance_transitions_fail_the_comparison() {
    let baseline = instances(0);
    for (seed, field) in [
        (1, "checkpoint"),
        (2, "verdict"),
        (3, "texts"),
        (4, "texts"),
    ] {
        let mutated = instances(seed);
        assert!(
            mutated.defects.get(field).map_or(0, |r| r.0)
                > baseline.defects.get(field).map_or(0, |r| r.0),
            "seed {seed} must add {field}: {mutated:?}"
        );
    }
}

#[test]
fn direct_child_resource_gates_need_a_language_interface() {
    let child = "component App\n  view\n    Child()\ncomponent Child\n  state open = true\n  resource r = read() when open as shape number\n  view\n    text `${r}`\n";
    assert_eq!(
        contract::compile(child).unwrap_err().id,
        "type-child-resource"
    );
    let each = "component App\n  state open = true\n  resource r = read(x) for x in [1] when open as shape number\n  view\n    text `${r}`\n";
    assert_eq!(
        contract::compile(each).unwrap_err().id,
        "syntax-resource-for-when"
    );
}

#[test]
fn every_staged_root_and_instance_write_keeps_its_declared_type() {
    let mut p = Pair::plan_seed(contract::compile("component App\n  state n = 0\n  action refuse\n    n = 1 / 0\n    n = 2\n  view\n    column\n      button \"root\" press=refuse testId=\"root\"\n      if true\n        Cell()\n      text `${n}`\ncomponent Cell\n  state n = 0\n  action refuse\n    n = 1 / 0\n    n = 2\n  view\n    button `${n}` press=refuse testId=\"instance\"\n").unwrap(), None);
    assert!(p.plan.slots.iter().any(|s| s.owner.is_some()));
    let mut report = Report::default();
    p.check(&mut report, p.boot_verdict, Verdict::Accepted, vec![], None);
    for test in ["root", "instance"] {
        p.press_instance(test, false, &mut report);
    }
    assert!(report.clean());
    assert_eq!(
        p.shell.0.turns.last().unwrap().verdict,
        Verdict::CommitRefused
    );
}

#[test]
fn instance_prop_thunks_keep_the_runners_unsettled_number_rule() {
    let plan = contract::compile("component App\n  state n = 0\n  view\n    column\n      if true\n        Cell(q=1 / n)\ncomponent Cell\n  props\n    q: number\n  state n = 0\n  derive opposite = -q\n  action bump\n    n = n + 1\n  view\n    button `${n}:${q}:${opposite}` press=bump testId=\"bump\"\n").unwrap();
    assert!(plan.derives.iter().any(|d| d.unsettled));
    for seeded in [false, true] {
        let mut p = Pair::plan_seed(plan.clone(), None);
        let mut report = Report::default();
        p.check(&mut report, p.boot_verdict, Verdict::Accepted, vec![], None);
        p.shell.0.state.memo.check_instances = seeded;
        p.shell.0.state.memo.clear();
        p.press_instance("bump", false, &mut report);
        assert_eq!(report.clean(), !seeded, "{:?}", report.defects);
    }
}

#[test]
fn published_record_mutations_are_rejected() {
    let baseline = instances(0);
    assert!(
        baseline.clean(),
        "record seeds require a clean baseline: {baseline:?}"
    );
    for (seed, field) in [
        (5, "root-writes"),
        (6, "instance-writes"),
        (7, "instance-writes"),
        (8, "instance-writes"),
    ] {
        let seeded = instances(seed);
        assert!(
            seeded.defects.contains_key(field),
            "seed {seed} must add {field}"
        );
    }
}

#[test]
fn seeded_boot_refusals_remain_in_the_product() {
    let cases = cases(9);
    assert_eq!(cases.len(), 36);
    assert!(cases.iter().all(|(_, r)| r.defects.contains_key("verdict")));
}
