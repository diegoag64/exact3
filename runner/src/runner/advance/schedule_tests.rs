use super::{checked_schedules::ClockSource, *};
use std::{fmt::Write, time::Instant};

fn fixture(rows: usize, due: usize, gated: bool) -> Runner<ClockSource> {
    let mut source = String::from(
        "component App
  state count = 0
  state on = false
  state key = 0
  state valid = 1
  action tick
    count = count + 1
  action arm
    on = true
  action cancel
    on = false
  action rekey
    key = key + 1
  action refuse
    on = false
    valid = 0
",
    );
    if gated {
        source.push_str("  task gate when on key=key\n    after(10, tick)\n");
    }
    for row in usize::from(gated)..rows {
        let delay = if row >= rows - due { 10 } else { 1000 };
        writeln!(
            source,
            "  task ordinary{row} mount\n    after({delay}, tick)"
        )
        .unwrap();
    }
    source.push_str(
        r#"  view
    column
      button "press" press=tick testId="press"
      for item in range(1 / valid) key=item
        text "valid"
"#,
    );
    let plan = contract::compile(&source).unwrap();
    assert_eq!(plan.timers.len(), rows);
    Runner::boot(
        plan,
        ClockSource,
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn bound(rows: usize, changed: usize) -> usize {
    changed * (12 + 12 * (rows + changed).max(2).next_power_of_two().ilog2() as usize)
}

fn measured(
    runner: &mut Runner<ClockSource>,
    label: &str,
    rows: usize,
    changed: usize,
    work: impl FnOnce(&mut Runner<ClockSource>),
) -> ([usize; 3], usize, usize) {
    runner.clock.timer_visits = TimerVisits::default();
    let start = Instant::now();
    work(runner);
    let visits = &runner.clock.timer_visits;
    let reading = (
        [visits.scans.get(), visits.checkpoint, visits.gates.get()],
        visits.earliest.get(),
        visits.index_work,
    );
    println!(
        "{label} N={rows} D={changed}: {reading:?}, {:?}",
        start.elapsed()
    );
    reading
}

#[test]
fn scheduled_step_visits_no_unchanged_timer_rows() {
    let mut failures = Vec::new();
    for rows in [8, 64, 512] {
        for changed in [1, 8] {
            let mut r = fixture(rows, changed, false);
            let (visits, reads, work) = measured(&mut r, "deadline", rows, 0, |r| {
                assert_eq!(r.next_scheduled_due_ms(), Some(10.0));
            });
            if visits != [0; 3] || reads != 1 || work != 0 {
                failures.push(format!("deadline {rows}: {visits:?}, {reads}, {work}"));
            }
            let (visits, _, work) = measured(&mut r, "steps", rows, changed, |r| {
                for _ in 0..changed {
                    assert!(r
                        .step_scheduled(10.0, 10.0)
                        .unwrap()
                        .unwrap()
                        .result
                        .unwrap()
                        .is_some());
                }
                assert!(r.step_scheduled(10.0, 10.0).unwrap().is_none());
                assert_eq!(r.slot("count"), Some(&Value::Number(changed as f64)));
            });
            if visits != [0; 3] || work == 0 || work > bound(rows, changed) {
                failures.push(format!("steps {rows}/{changed}: {visits:?}, {work}"));
            }
        }

        let mut r = fixture(rows, 0, false);
        let view = r.kernel().find_first_by_test_id("press").unwrap();
        let view = r.kernel().node_by_key(view).unwrap().id;
        let (visits, reads, work) = measured(&mut r, "press", rows, 0, |r| {
            let input = r.dispatch_at(view, Event::Press, 1.0);
            assert!(input.error.is_none());
            assert_eq!(input.receipts.len(), 1);
            assert_eq!(r.slot("count"), Some(&Value::Number(1.0)));
        });
        if visits != [0; 3] || reads != 1 || work != 0 {
            failures.push(format!("press {rows}: {visits:?}, {reads}, {work}"));
        }

        let mut r = fixture(rows, 0, true);
        assert!(r.advance_timed(1.0).error.is_none());
        for (action, deadline) in [("arm", 11.0), ("rekey", 12.0), ("cancel", 1000.0)] {
            if action == "rekey" {
                assert!(r.advance_timed(2.0).error.is_none());
            }
            let (visits, _, work) = measured(&mut r, action, rows, 1, |r| {
                r.act(action, vec![]).unwrap();
            });
            if visits[..2] != [0, 0] || work == 0 || work > bound(rows, 1) {
                failures.push(format!("{action} {rows}: {visits:?}, {work}"));
            }
            assert_eq!(r.next_scheduled_due_ms(), Some(deadline));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_refused_view_restores_the_cancelled_timer() {
    assert_eq!(refused_turn(AgendaSeed::None), Ok(()));
}

fn refused_turn(seed: AgendaSeed) -> Result<(), &'static str> {
    let mut r = fixture(64, 0, true);
    r.act("arm", vec![]).unwrap();
    assert_eq!(r.next_scheduled_due_ms(), Some(10.0));
    let before = r.tasks();
    r.clock.timer_visits.seed = seed;
    assert!(r.act("refuse", vec![]).is_err());
    assert_eq!(r.slot("on"), Some(&Value::Bool(true)));
    assert_eq!(r.tasks(), before);
    if r.next_scheduled_due_ms() != Some(10.0) {
        return Err("refusal lost the previous deadline");
    }
    let step = r.step_scheduled(10.0, 10.0).unwrap().unwrap();
    assert!(step.result.unwrap().is_some());
    assert_eq!(r.slot("count"), Some(&Value::Number(1.0)));
    Ok(())
}

fn deadline_read(seed: AgendaSeed) -> Result<(), &'static str> {
    let mut r = fixture(64, 1, false);
    r.clock.timer_visits.seed = seed;
    assert_eq!(r.next_scheduled_due_ms(), Some(10.0));
    if r.clock.timer_visits.scans.get() > 0 {
        return Err("the deadline read scanned retained rows");
    }
    assert_eq!(r.clock.timer_visits.earliest.get(), 1);
    Ok(())
}

fn press_after_cancel(seed: AgendaSeed) -> Result<(), &'static str> {
    let mut r = fixture(64, 0, true);
    r.act("arm", vec![]).unwrap();
    r.clock.timer_visits.seed = seed;
    r.act("cancel", vec![]).unwrap();
    r.clock.timer_visits.seed = AgendaSeed::None;
    assert_eq!(r.tasks()[0].1, None);
    let view = r.kernel().find_first_by_test_id("press").unwrap();
    let view = r.kernel().node_by_key(view).unwrap().id;
    let result = r.dispatch_at(view, Event::Press, 10.0);
    assert!(result.error.is_none(), "{:?}", result.error);
    if result.receipts.len() != 1 {
        return Err("a press fired a cancelled timer");
    }
    assert_eq!(r.slot("count"), Some(&Value::Number(1.0)));
    assert_eq!(r.next_scheduled_due_ms(), Some(1000.0));
    Ok(())
}

fn tied_rearm(seed: AgendaSeed) -> Result<(), &'static str> {
    let mut r = fixture(64, 1, true);
    r.clock.timer_visits.seed = seed;
    r.act("arm", vec![]).unwrap();
    let step = r.step_scheduled(10.0, 10.0).unwrap().unwrap();
    if step.occurrence.source
        != (ScheduledSource::Gate {
            row: 0,
            generation: 1,
        })
    {
        return Err("insertion order overtook the plan row");
    }
    assert!(step.result.unwrap().is_some());
    Ok(())
}

#[test]
fn the_index_seeds_are_refused_for_their_own_reasons() {
    for (check, seed, why) in [
        (
            deadline_read as fn(_) -> _,
            AgendaSeed::ScanDeadline,
            "the deadline read scanned retained rows",
        ),
        (
            press_after_cancel,
            AgendaSeed::KeepCancelled,
            "a press fired a cancelled timer",
        ),
        (
            tied_rearm,
            AgendaSeed::InsertionOrder,
            "insertion order overtook the plan row",
        ),
        (
            refused_turn,
            AgendaSeed::SkipRestore,
            "refusal lost the previous deadline",
        ),
    ] {
        assert_eq!(check(AgendaSeed::None), Ok(()));
        assert_eq!(check(seed), Err(why));
        println!("refused seed: {why}");
    }
}

#[test]
fn the_index_matches_the_row_scan_through_clock_selections() {
    let plan = contract::compile(
        r#"component App
  action noop
  task plain mount
    after(12, noop)
  task idle mount
    after(9, noop, wait=idle, max=3)
  task scroll mount
    after(10, noop, wait=scrollend, max=2)
  task frame mount
    after(8, noop, wait=frame)
  task virtual mount
    every(frame, noop)
  task change when true key=0
    change(noop)
  view
    text "timer"
"#,
    )
    .unwrap();
    let mut r = Runner::boot(
        plan,
        ClockSource,
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    r.verify_timer_index().unwrap();
    assert_eq!(r.due_timer(0.0, true, true), r.scan_timer(0.0, true, true));
    let change = r.step_scheduled(0.0, 0.0).unwrap().unwrap();
    assert!(matches!(
        change.occurrence.source,
        ScheduledSource::Gate { row: 5, .. }
    ));
    assert!(change.result.unwrap().is_some());
    r.verify_timer_index().unwrap();
    let mut comparisons = 0;
    for selection in [0, 1, 2] {
        match selection {
            0 => {}
            1 => r.set_live_clock(Some(Box::new(|| 18.0))),
            2 => r.set_live_clock(None),
            _ => unreachable!(),
        }
        r.verify_timer_index().unwrap();
        for mask in 0..16 {
            r.hold_waits(WaitKinds::from_bits(mask << 1));
            r.verify_timer_index().unwrap();
            for native in [false, true] {
                r.use_native_timers(native);
                r.verify_timer_index().unwrap();
                for frames in [false, true] {
                    for timers in [false, true] {
                        for cutoff in [0., 8., 9., 10., 11., 12., 16., 18., 33., 1000.] {
                            let reads = r.clock.timer_visits.earliest.get();
                            let scans = r.clock.timer_visits.scans.get();
                            let indexed = r.due_timer(cutoff, timers, frames);
                            assert_eq!(r.clock.timer_visits.earliest.get(), reads + 1);
                            assert_eq!(r.clock.timer_visits.scans.get(), scans);
                            let scanned = r.scan_timer(cutoff, timers, frames);
                            assert_eq!(
                                indexed, scanned,
                                "{selection}/{mask}/{native}/{frames}/{timers}/{cutoff}"
                            );
                            comparisons += 1;
                        }
                    }
                }
            }
        }
    }
    assert_eq!(comparisons, 3840);
}

#[test]
fn retained_rows_in_tolerance_and_wait_scans() {
    for unrelated in [8, 64, 512] {
        let mut source = String::from(concat!(
            "component App\n",
            "  state trace = 0\n",
            "  action tick\n    trace = trace + 1\n",
            "  task tolerant mount\n    after(10, tick, tolerance=5)\n",
            "  task waiting mount\n    after(8, tick, wait=scrollend)\n",
        ));
        for i in 0..unrelated {
            writeln!(source, "  task later{i} mount\n    after(1000, tick)").unwrap();
        }
        source.push_str("  view\n    text `${trace}`\n");
        let plan = contract::compile(&source).unwrap();
        assert_eq!(plan.timers.len(), unrelated + 2);
        let mut runner = Runner::boot(
            plan,
            ClockSource,
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        runner.verify_timer_index().unwrap();
        runner.set_live_clock(Some(Box::new(|| 8.0)));
        runner.verify_timer_index().unwrap();
        runner.hold_waits(WaitKinds::SCROLLEND);
        runner.verify_timer_index().unwrap();
        assert!(runner.advance_timed(8.0).receipts.is_empty());
        runner.verify_timer_index().unwrap();

        let start = Instant::now();
        assert_eq!(runner.timer_wake_ms(), Some(15.0));
        let tolerance = (runner.clock.timer_visits.tolerance.get(), start.elapsed());
        let start = Instant::now();
        assert_eq!(
            runner.waits().scrollend,
            crate::runner::Wait {
                held: true,
                due_ms: None
            }
        );
        let waits = (runner.clock.timer_visits.wait_reads.get(), start.elapsed());
        let start = Instant::now();
        let admission = runner.release_waits(WaitKinds::SCROLLEND, 8.0);
        let release = (runner.clock.timer_visits.wait_releases, start.elapsed());
        runner.verify_timer_index().unwrap();
        assert!(admission.advanced.error.is_none());
        assert_eq!(admission.advanced.receipts.len(), 1);
        assert_eq!(runner.slot("trace"), Some(&Value::Number(1.0)));
        assert_eq!(runner.clock.timer_visits.scans.get(), 0);
        assert!([tolerance.0, waits.0, release.0]
            .into_iter()
            .all(|visits| visits <= unrelated + 2));
        println!("N={unrelated}: tolerance={tolerance:?}, waits={waits:?}, release={release:?}");
    }
}

#[test]
fn an_unselected_clock_keeps_timer_behavior_without_an_index() {
    let indexed = fixture(8, 1, false);
    let mut scanned = Runner::boot(
        indexed.plan().clone(),
        (),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    scanned.verify_timer_index().unwrap();
    assert_eq!(scanned.next_scheduled_due_ms(), Some(10.0));
    assert!(scanned.advance_one_timed(10.0).error.is_none());
    scanned.verify_timer_index().unwrap();
    assert_eq!(scanned.slot("count"), Some(&Value::Number(1.0)));
    assert_eq!(scanned.next_scheduled_due_ms(), Some(1000.0));
    let bytes = std::mem::size_of::<Option<Box<super::agenda::Agenda>>>();
    assert_eq!(bytes, std::mem::size_of::<usize>());
    println!("agenda slot: {bytes} B");
}
