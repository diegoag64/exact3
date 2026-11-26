use super::runner_crate as exact_runner;
use super::verify_timer_index;
use exact_kernel::{CommitReceipt, Kernel};
use exact_plan::{builder::PlanBuilder, generated::SourcesId, Plan, Value};
use exact_runner::{
    Advanced, DataError, DataSource, Outcome, Response, Runner, RunnerError, ScheduledSource,
    ScheduledStep, WaitKinds, MAX_CLOCK_MS,
};
use std::{cell::RefCell, rc::Rc};

pub struct ClockSource;

impl DataSource for ClockSource {
    fn selects_timer_index() -> bool {
        true
    }

    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        ().query(source, args)
    }
}

fn plan(tasks: &str) -> Plan {
    fixture_plan(tasks, "", "${trace}")
}

fn fixture_plan(tasks: &str, extra: &str, text: &str) -> Plan {
    fixture_with_view(tasks, extra, &format!("    text `{text}`"))
}

fn fixture_with_view(tasks: &str, extra: &str, view: &str) -> Plan {
    contract::compile(&format!(
        "component App\n  state trace = 0 persist\n  state seen = 0\n  state gate = false\n  state revision = 0\n  state divisor = 0\n  action first\n    trace = trace * 10 + 1\n    seen = performanceNow()\n    gate = true\n  action second\n    trace = trace * 10 + 2\n    seen = performanceNow()\n  action cancel\n    gate = false\n  action rekey\n    revision = revision + 1\n  action refuse\n    gate = false\n    trace = trace + 1 / divisor\n{extra}\n{tasks}\n  view\n{view}\n"
    ))
    .unwrap()
}

fn boot(plan: Plan) -> Runner<ClockSource> {
    let runner = Runner::boot(
        plan,
        ClockSource,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    index(&runner, "boot").unwrap();
    runner
}

fn index(runner: &Runner<ClockSource>, operation: &str) -> Result<(), String> {
    verify_timer_index(runner).map_err(|error| format!("after {operation}: {error}"))
}

type ScheduledState = (f64, Vec<(String, Option<f64>)>, Vec<Value>, u64);

fn state(r: &Runner<ClockSource>) -> ScheduledState {
    (
        r.now_ms(),
        r.tasks(),
        ["trace", "seen", "gate", "revision", "divisor"]
            .map(|slot| r.slot(slot).unwrap().clone())
            .to_vec(),
        r.kernel().epoch(),
    )
}

fn journal(r: &Runner<ClockSource>) -> Vec<String> {
    r.journal().map(str::to_owned).collect()
}

fn operation_journal(r: &Runner<ClockSource>) -> Vec<String> {
    journal(r)
        .into_iter()
        .filter(|line| !line.contains(" advance → "))
        .collect()
}

fn assert_horizon_journal(
    whole: &Runner<ClockSource>,
    stepped: &Runner<ClockSource>,
    advance: &Advanced,
) {
    let mut expected = journal(stepped);
    if advance.error.is_none() {
        let last = advance.receipts.last().unwrap();
        expected.push(format!(
            "t={} advance → {} timers fired, epoch {}",
            exact_runner::agent::num(advance.now_ms),
            advance.receipts.len(),
            last.receipt.epoch
        ));
    }
    assert_eq!(journal(whole), expected);
}

fn step(
    r: &mut Runner<ClockSource>,
    cutoff_ms: f64,
    observed_ms: f64,
) -> Result<Option<ScheduledStep>, RunnerError> {
    let result = r.step_scheduled(cutoff_ms, observed_ms);
    index(r, "scheduled step").unwrap();
    result
}

fn next(r: &mut Runner<ClockSource>, cutoff_ms: f64, observed_ms: f64) -> ScheduledStep {
    step(r, cutoff_ms, observed_ms).unwrap().unwrap()
}

fn timed(r: &Runner<ClockSource>, a: &Advanced) -> Vec<(f64, CommitReceipt)> {
    assert_eq!(r.now_ms(), a.now_ms);
    a.receipts
        .iter()
        .map(|t| (t.at_ms, t.receipt.clone()))
        .collect()
}

#[derive(Clone, Copy, Debug)]
enum Horizon {
    TimerTie,
    CappedWaitTie,
    RepeatingTimer,
    ZeroDelayRearm,
    EarlierRearm,
    TimerPollTie,
    BeforePoll,
    AfterPoll,
    TakeoverRefusal,
    RepeatingWaitRefusal,
    EarlierPollRefusal,
}

impl Horizon {
    const ALL: [Self; 11] = [
        Self::TimerTie,
        Self::CappedWaitTie,
        Self::RepeatingTimer,
        Self::ZeroDelayRearm,
        Self::EarlierRearm,
        Self::TimerPollTie,
        Self::BeforePoll,
        Self::AfterPoll,
        Self::TakeoverRefusal,
        Self::RepeatingWaitRefusal,
        Self::EarlierPollRefusal,
    ];

    fn check(
        self,
        d: u32,
        late: bool,
        step: impl Fn(&mut Runner<ClockSource>, f64, f64) -> ScheduledStep,
    ) -> Vec<&'static str> {
        let first = format!("  task a mount\n    after({d}, first)");
        let due = f64::from(d);
        let (tasks, cutoff, trace, receipts, requests) = match self {
            Self::TimerTie => (
                format!("{first}\n  task b mount\n    after({d}, second)"),
                due, 12.0, 2, 0,
            ),
            Self::CappedWaitTie => (
                format!("  task b mount\n    after({}, second, wait=idle, max=1)\n{first}", d - 1),
                due, 12.0, 2, 0,
            ),
            Self::RepeatingTimer => (
                format!("  task a mount\n    every({d}, second)"),
                due * 3.0, 222.0, 3, 0,
            ),
            Self::ZeroDelayRearm => (
                format!("{first}\n  task b when gate key=revision\n    change(second)\n  task c mount\n    after({d}, rekey)"),
                due, 122.0, 4, 0,
            ),
            Self::EarlierRearm => (
                format!("{first}\n  task b when gate\n    after(1, second)\n  task c mount\n    after({}, first)", d + 2),
                due + 2.0, 121.0, 3, 0,
            ),
            Self::TimerPollTie => (
                format!("  task later mount\n    after({}, second)\n{first}", d + 100),
                due, 1.0, 2, 1,
            ),
            Self::BeforePoll => (first, due, 1.0, 1, 0),
            Self::AfterPoll => (first, due + 3.0, 1.0, 2, 1),
            Self::TakeoverRefusal => (
                format!("  task a mount\n    after({d}, first, wait=frame)\n  task b mount\n    after({d}, refuse)"),
                due + 2.0, 1.0, 1, 0,
            ),
            Self::RepeatingWaitRefusal => (
                format!("  task a mount\n    every({d}, refuse, wait=scrollend)"),
                due * 4.0, 0.0, 0, 0,
            ),
            Self::EarlierPollRefusal => (
                format!("  task a mount\n    after({d}, refuse)"),
                due, 0.0, 0, 0,
            ),
        };
        let period = match self {
            Self::TimerPollTie => Some(due),
            Self::BeforePoll | Self::AfterPoll => Some(due + 2.0),
            Self::EarlierPollRefusal => Some(due - 1.0),
            _ => None,
        };
        let mut whole = horizon_runner(&tasks, period);
        let mut stepped = horizon_runner(&tasks, period);
        let live = matches!(
            self,
            Self::CappedWaitTie | Self::BeforePoll | Self::AfterPoll
        );
        let observed = if late {
            match self {
                Self::BeforePoll => due + 1.0,
                Self::AfterPoll => cutoff,
                Self::RepeatingWaitRefusal => cutoff,
                _ => cutoff + 1.0,
            }
        } else {
            cutoff
        };
        if live {
            whole.set_live_clock(Some(Box::new(move || observed)));
            stepped.set_live_clock(Some(Box::new(|| panic!("step sampled the host clock"))));
            index(&whole, "installing live clock for advance").unwrap();
            index(&stepped, "installing live clock for step").unwrap();
        }
        if matches!(self, Self::CappedWaitTie) {
            for r in [&mut whole, &mut stepped] {
                r.hold_waits(WaitKinds::IDLE);
                index(r, "holding idle waits").unwrap();
                assert_eq!(r.waits().idle.due_ms, Some(due - 1.0));
            }
        }
        if matches!(self, Self::TakeoverRefusal) {
            for r in [&mut whole, &mut stepped] {
                r.set_live_clock(Some(Box::new(move || cutoff)));
                index(r, "installing takeover clock").unwrap();
                r.set_live_clock(None);
                index(r, "seek takeover").unwrap();
            }
        }

        let mut expected = Vec::new();
        let error = loop {
            let a = if matches!(self, Self::CappedWaitTie) {
                let release = whole.release_waits(WaitKinds::IDLE, cutoff);
                assert!(release.continuing);
                release.advanced
            } else {
                whole.advance_timed(cutoff)
            };
            index(&whole, "advancing the comparison clock").unwrap();
            expected.extend(timed(&whole, &a));
            assert!(
                expected.len() <= receipts,
                "{self:?} oracle ran too many callbacks"
            );
            if !a.needs_apply {
                break a.error.map(|e| format!("{e:?}"));
            }
            assert!(
                !a.receipts.is_empty(),
                "{self:?} oracle yielded without a receipt"
            );
        };
        if matches!(self, Self::CappedWaitTie) {
            let done = whole.release_waits(WaitKinds::IDLE, cutoff);
            index(&whole, "releasing idle wait").unwrap();
            assert!(!done.continuing);
            assert!(done.advanced.error.is_none() && done.advanced.receipts.is_empty());
        }
        assert_eq!(expected.len(), receipts, "{self:?} oracle receipt count");
        assert_eq!(whole.slot("trace"), Some(&Value::Number(trace)), "{self:?}");
        assert_eq!(
            error.is_some(),
            matches!(
                self,
                Self::TakeoverRefusal | Self::RepeatingWaitRefusal | Self::EarlierPollRefusal
            ),
            "{self:?} oracle refusal"
        );

        let mut actual = Vec::new();
        let mut actual_error = None;
        let mut steps = 0;
        let mut all_late = true;
        while let Some(eligible) = stepped.next_scheduled_due_ms().filter(|at| *at <= cutoff) {
            let observation = if late {
                observed
            } else if live {
                cutoff
            } else {
                eligible
            };
            let step = step(&mut stepped, cutoff, observation);
            all_late &= observation > eligible && observation > step.occurrence.nominal_ms;
            steps += 1;
            match step.result {
                Ok(Some(receipt)) => actual.push((step.observed_ms, receipt)),
                Ok(None) => return vec!["step ran without a receipt"],
                Err(error) => {
                    actual_error = Some(format!("{error:?}"));
                    break;
                }
            }
            if steps > receipts + 1 {
                return vec!["too many steps"];
            }
        }

        let writes = whole.take_store_writes();
        index(&whole, "draining stored writes").unwrap();
        let request = |mut r: exact_runner::RequestOut| {
            let has_module = r.request.module.take().is_some();
            (r, has_module)
        };
        let expected_requests: Vec<_> = whole.take_requests().into_iter().map(request).collect();
        let actual_requests: Vec<_> = stepped.take_requests().into_iter().map(request).collect();
        index(&whole, "draining advance requests").unwrap();
        index(&stepped, "draining step requests").unwrap();
        assert_eq!(
            expected_requests.len(),
            requests,
            "{self:?} oracle requests"
        );

        let actual_writes = stepped.take_store_writes();
        index(&stepped, "draining stepped writes").unwrap();
        [
            (!late || all_late, "observation followed eligibility"),
            (actual_error == error, "refusal"),
            (actual == expected, "timed receipts"),
            (
                state(&whole) == state(&stepped),
                "clock, arms, slots and revision",
            ),
            (
                operation_journal(&whole) == operation_journal(&stepped),
                "journal",
            ),
            (writes == actual_writes, "persisted writes"),
            (expected_requests == actual_requests, "requests"),
            (
                !live || whole.timer_due_ms() == stepped.next_scheduled_due_ms(),
                "pending live deadlines",
            ),
        ]
        .into_iter()
        .filter_map(|(agrees, what)| (!agrees).then_some(what))
        .collect()
    }
}

#[test]
fn generated_horizons_match_advance() {
    let mut schedules = 0;
    let mut failures = Vec::new();
    // The takeover sizes all put the next virtual frame after the takeover.
    for deadline in [4, 10, 20] {
        for class in Horizon::ALL {
            for late in [false, true] {
                let mismatches = class.check(deadline, late, next);
                if !mismatches.is_empty() {
                    failures.push(format!(
                        "{class:?} at {deadline}, late={late}: {}",
                        mismatches.join(", ")
                    ));
                }
                schedules += 1;
            }
        }
    }
    assert_eq!(schedules, 66);
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

#[test]
fn horizon_checks_refuse_reordered_and_spent_work() {
    let poll_first = Horizon::EarlierPollRefusal.check(10, true, |r, _, observed| {
        next(r, r.next_scheduled_due_ms().unwrap(), observed)
    });
    assert!(poll_first.contains(&"requests"), "{poll_first:?}");

    let spent_beats = Horizon::RepeatingWaitRefusal.check(10, true, |r, cutoff, observed| {
        let refused = next(r, cutoff, observed);
        for due in [20.0, 30.0, 40.0] {
            assert_eq!(r.next_scheduled_due_ms(), Some(due));
            assert!(next(r, cutoff, observed).result.is_err());
        }
        refused
    });
    assert_eq!(spent_beats, ["clock, arms, slots and revision", "journal"]);

    let hidden_wait = Horizon::TakeoverRefusal.check(10, false, |r, cutoff, _| {
        r.hold_waits(WaitKinds::FRAME);
        index(r, "holding frame wait").unwrap();
        r.set_live_clock(Some(Box::new(move || cutoff)));
        index(r, "installing frame clock").unwrap();
        let refused = next(r, cutoff, cutoff);
        r.set_live_clock(None);
        index(r, "releasing frame clock").unwrap();
        refused
    });
    assert_eq!(
        hidden_wait,
        [
            "timed receipts",
            "clock, arms, slots and revision",
            "journal",
            "persisted writes"
        ]
    );
}

#[test]
fn generated_on_time_horizons_match_advance() {
    let mut schedules = 0;
    for deadline in [1, 17, 64] {
        for live in [false, true] {
            for fixture in ["tie", "wait", "gate", "refusal"] {
                let second = match fixture {
                    "wait" if live => "  task b when gate\n    after(1, second, wait=scrollend, max=1)".into(),
                    "wait" => "  task b when gate\n    after(1, second, wait=frame)".into(),
                    "gate" => "  task b when gate\n    after(1, second)".into(),
                    "refusal" => format!("  task b mount\n    after({deadline}, refuse)\n  task c mount\n    after({deadline}, second)"),
                    "tie" => format!("  task b mount\n    after({deadline}, second)"),
                    _ => unreachable!(),
                };
                let horizon = match fixture {
                    "wait" if live => f64::from(deadline + 2),
                    "wait" => exact_runner::frame_at_or_after(f64::from(deadline + 1)),
                    "gate" => f64::from(deadline + 1),
                    _ => f64::from(deadline),
                };
                let mut a = boot(plan(&format!(
                    "  task a mount\n    after({deadline}, first)\n{second}"
                )));
                let mut b = boot(a.plan().clone());
                let samples = live.then(|| {
                    script(
                        &mut a,
                        [f64::from(deadline), f64::from(deadline), horizon, horizon],
                    )
                });
                if live {
                    b.set_live_clock(Some(Box::new(|| panic!("step samples the live clock"))));
                    index(&b, "installing step clock").unwrap();
                    if fixture == "wait" {
                        for runner in [&mut a, &mut b] {
                            runner.hold_waits(WaitKinds::ALL);
                            index(runner, "holding waits").unwrap();
                        }
                    }
                }
                let whole = a.advance_timed(horizon);
                index(&a, "advancing on-time clock").unwrap();
                let mut receipts = Vec::new();
                let mut error = None;
                while let Some(due) = b.next_scheduled_due_ms().filter(|due| *due <= horizon) {
                    let step = next(&mut b, horizon, due);
                    if !receipts.is_empty() && fixture == "wait" {
                        assert_eq!(
                            step.occurrence.source,
                            ScheduledSource::Wait {
                                row: 1,
                                generation: 1
                            }
                        );
                        assert_eq!(step.occurrence.nominal_ms, f64::from(deadline + 1));
                    }
                    match step.result {
                        Ok(Some(receipt)) => receipts.push((step.observed_ms, receipt)),
                        Ok(None) => panic!("fixture must commit a receipt"),
                        Err(refused) => {
                            error = Some(format!("{refused:?}"));
                            break;
                        }
                    }
                    assert!(receipts.len() <= 2, "{fixture} ran too many callbacks");
                }
                assert_eq!(
                    error,
                    whole.error.as_ref().map(|e| format!("{e:?}")),
                    "{fixture}"
                );
                assert_eq!(receipts, timed(&a, &whole), "{fixture}");
                assert_eq!(state(&a), state(&b), "{fixture}");
                assert_horizon_journal(&a, &b, &whole);
                let writes = a.take_store_writes();
                assert!(!writes.is_empty(), "fixture must persist writes");
                assert_eq!(writes, b.take_store_writes(), "{fixture}");
                if let Some(samples) = samples {
                    assert_eq!(
                        *samples.borrow(),
                        [f64::from(deadline), f64::from(deadline), horizon, horizon],
                        "{fixture}"
                    );
                }
                assert_eq!(receipts.len(), if fixture == "refusal" { 1 } else { 2 });
                assert_eq!(error.is_some(), fixture == "refusal");
                schedules += 1;
            }
        }
    }
    assert_eq!(schedules, 24);
}

#[test]
fn a_keyed_change_rearms_at_the_same_nominal_time() {
    let mut r = boot(plan(concat!(
        "  task a mount\n    after(10, first)\n",
        "  task b when gate key=revision\n    change(second)\n",
        "  task c mount\n    after(10, rekey)"
    )));
    let mut a = boot(r.plan().clone());
    for id in [
        ScheduledSource::Timer {
            row: 0,
            generation: 0,
        },
        ScheduledSource::Gate {
            row: 1,
            generation: 1,
        },
        ScheduledSource::Timer {
            row: 2,
            generation: 0,
        },
        ScheduledSource::Gate {
            row: 1,
            generation: 2,
        },
    ] {
        let step = next(&mut r, 10.0, 10.0);
        assert_eq!(
            (step.occurrence.source, step.occurrence.nominal_ms),
            (id, 10.0)
        );
        let whole = a.advance_timed(10.0);
        index(&a, "advancing on rearm").unwrap();
        assert_eq!(
            step.result.unwrap(),
            Some(whole.receipts[0].receipt.clone())
        );
        assert_eq!(whole.receipts.len(), 1);
        assert_eq!(state(&r), state(&a));
        assert_eq!(operation_journal(&r), operation_journal(&a));
    }
    assert_eq!(r.next_scheduled_due_ms(), None);
    assert_eq!(r.slot("trace"), Some(&Value::Number(122.0)));
}

const TIE: &str = "  task a mount\n    after(10, first)\n  task b mount\n    after(10, second)";

#[derive(Clone, Copy, Debug)]
enum Seed {
    TwoOccurrences,
    CutoffAsNominal,
    SampleClock,
}

fn prefix(seed: Option<Seed>) -> Result<(), &'static str> {
    let mut r = boot(plan(TIE));
    let mut replay = boot(r.plan().clone());
    let reads = Rc::new(RefCell::new(0));
    let clock_reads = reads.clone();
    r.set_live_clock(Some(Box::new(move || {
        *clock_reads.borrow_mut() += 1;
        30.0
    })));
    index(&r, "installing observed clock").unwrap();
    replay.set_live_clock(Some(Box::new(|| 30.0)));
    index(&replay, "installing replay clock").unwrap();
    let before = (state(&r), journal(&r), r.next_scheduled_due_ms());
    assert_eq!(before.2, Some(10.0));
    assert!(step(&mut r, 9.0, 30.0).unwrap().is_none());
    assert_eq!(before, (state(&r), journal(&r), r.next_scheduled_due_ms()));

    let mut first = next(&mut r, 20.0, 30.0);
    match seed {
        Some(Seed::TwoOccurrences) => {
            next(&mut r, 20.0, 30.0);
        }
        Some(Seed::CutoffAsNominal) => first.occurrence.nominal_ms = 20.0,
        Some(Seed::SampleClock) => {
            r.set_live_clock(None);
            index(&r, "sampling seeded clock").unwrap();
        }
        None => {}
    }
    if *reads.borrow() != 0 {
        return Err("sampled the host clock");
    }
    if first.occurrence.nominal_ms != 10.0 {
        return Err("nominal time changed to the cutoff");
    }
    if r.next_scheduled_due_ms() != Some(10.0) {
        return Err("the second occurrence was consumed");
    }
    assert_eq!(
        first.occurrence.source,
        ScheduledSource::Timer {
            row: 0,
            generation: 0
        }
    );
    assert_eq!(first.observed_ms, 30.0);
    assert!(first.result.unwrap().is_some());
    assert_eq!(r.slot("trace"), Some(&Value::Number(1.0)));
    assert_eq!(r.slot("seen"), Some(&Value::Number(30.0)));
    assert_eq!(
        next(&mut replay, 10.0, 30.0).occurrence.source,
        first.occurrence.source
    );
    assert_eq!(state(&r), state(&replay));
    assert_eq!(journal(&r), journal(&replay));
    assert_eq!(
        next(&mut r, 10.0, 30.0).occurrence.source,
        ScheduledSource::Timer {
            row: 1,
            generation: 0
        }
    );
    assert_eq!(r.slot("trace"), Some(&Value::Number(12.0)));
    Ok(())
}

#[test]
fn no_due_is_read_only_and_the_tied_prefix_replays() {
    assert_eq!(prefix(None), Ok(()));
}

#[test]
fn occurrence_seeds_are_refused_for_their_own_reason() {
    assert_eq!(
        prefix(Some(Seed::TwoOccurrences)),
        Err("the second occurrence was consumed")
    );
    assert_eq!(
        prefix(Some(Seed::CutoffAsNominal)),
        Err("nominal time changed to the cutoff")
    );
    assert_eq!(
        prefix(Some(Seed::SampleClock)),
        Err("sampled the host clock")
    );
}

#[test]
fn a_refused_occurrence_spends_only_its_own_firing() {
    let mut r = boot(plan(&format!(
        "{TIE}\n  task bad mount\n    after(9, refuse)"
    )));
    let mut a = boot(r.plan().clone());
    let main = a.advance_timed(10.0);
    index(&a, "advancing to refusal").unwrap();
    let failed = next(&mut r, 10.0, 9.0);
    assert_eq!(
        failed.occurrence.source,
        ScheduledSource::Timer {
            row: 2,
            generation: 0
        }
    );
    assert_eq!(failed.occurrence.nominal_ms, 9.0);
    assert_eq!(failed.observed_ms, 9.0);
    assert_eq!(
        format!("{:?}", failed.result.unwrap_err()),
        format!("{:?}", main.error.unwrap())
    );
    assert_eq!(state(&a), state(&r));
    assert_eq!(journal(&a), journal(&r));
    assert_eq!(r.next_scheduled_due_ms(), Some(10.0));
    assert_eq!(
        next(&mut r, 10.0, 10.0).occurrence.source,
        ScheduledSource::Timer {
            row: 0,
            generation: 0
        }
    );
    assert_eq!(r.slot("trace"), Some(&Value::Number(1.0)));
}

#[test]
fn invalid_times_leave_the_next_occurrence_armed() {
    let mut r = boot(plan(TIE));
    let before = (state(&r), journal(&r));
    assert!(matches!(
        step(&mut r, f64::NAN, 10.0),
        Err(RunnerError::NonFiniteClock)
    ));
    assert!(matches!(
        step(&mut r, 10.0, MAX_CLOCK_MS.next_up()),
        Err(RunnerError::ClockOutOfRange)
    ));
    assert_eq!((state(&r), journal(&r)), before);
    assert_eq!(r.next_scheduled_due_ms(), Some(10.0));
}

#[test]
fn aborting_a_gated_wait_leaves_no_occurrence_to_run() {
    let mut r = boot(plan(
        "  task b when gate\n    after(10, second, wait=frame)",
    ));
    r.act("first", vec![]).unwrap();
    index(&r, "arming gated wait").unwrap();
    assert_eq!(
        r.next_scheduled_due_ms(),
        Some(exact_runner::frame_at_or_after(10.0))
    );
    r.act("cancel", vec![]).unwrap();
    index(&r, "aborting gated wait").unwrap();
    let before = (state(&r), journal(&r));
    assert!(step(&mut r, 100.0, 100.0).unwrap().is_none());
    assert_eq!(r.next_scheduled_due_ms(), None);
    assert_eq!((state(&r), journal(&r)), before);
}

#[test]
fn the_installed_platform_clock_continues_after_an_explicit_step() {
    let mut r = boot(plan(TIE));
    let origin = std::time::Instant::now();
    r.set_live_clock(Some(Box::new(move || {
        20.0 + origin.elapsed().as_secs_f64() * 1000.0
    })));

    index(&r, "installing platform clock").unwrap();
    let step = next(&mut r, 10.0, 10.0);
    assert_eq!(step.observed_ms, 10.0);
    assert!(step.result.unwrap().is_some());
    let legacy = r.advance_timed(10.0);
    index(&r, "advancing with platform clock").unwrap();
    assert!(legacy.error.is_none());
    assert_eq!(legacy.receipts.len(), 1);
    assert!(legacy.now_ms >= 20.0);
    assert_eq!(r.slot("trace"), Some(&Value::Number(12.0)));
    assert_eq!(r.next_scheduled_due_ms(), None);
}

fn bound_poll(plan: Plan, period: Option<f64>) -> Runner<ClockSource> {
    let Some(period) = period else {
        return boot(plan);
    };
    let mut builder = PlanBuilder::from_plan(plan);
    builder.module(
        SourcesId(0),
        ("meter", "@fixture/meter"),
        "readMeter",
        false,
        true,
        "always",
        "",
        &format!(r#"{{"takes":[],"poll":{{"option":"period","default":{period}}}}}"#),
    );
    let mut r = boot(builder.finish().unwrap());
    r.bind_extensions(&["meter"], &[]);
    index(&r, "binding poll extension").unwrap();
    assert!(r.apply_announced().1.is_none());
    index(&r, "applying announced extension").unwrap();
    answer_poll(&mut r);
    r
}

fn answer_poll(r: &mut Runner<ClockSource>) {
    let [request]: [_; 1] = r.take_requests().try_into().unwrap();
    index(r, "taking poll request").unwrap();
    r.fulfill(
        request.ticket,
        Outcome::Response(Response {
            status: 200,
            headers: vec![],
            body: b"1".to_vec(),
        }),
    )
    .unwrap()
    .unwrap();
    index(r, "fulfilling poll request").unwrap();
}

const METER: &str = "  resource meter = readMeter() as shape number else empty()";

fn horizon_runner(tasks: &str, period: Option<f64>) -> Runner<ClockSource> {
    let plan = if period.is_some() {
        fixture_plan(tasks, METER, "${trace}:${meter}")
    } else {
        plan(tasks)
    };
    bound_poll(plan, period)
}

fn polling() -> Runner<ClockSource> {
    horizon_runner("  task timer mount\n    after(40, first)", Some(50.0))
}

#[test]
fn a_poll_below_clock_resolution_has_distinct_firings() {
    let mut r = horizon_runner("", Some(1e-17));
    assert!(r.advance_timed(1.0).error.is_none());
    index(&r, "advancing below clock resolution").unwrap();
    answer_poll(&mut r);
    assert_eq!(r.next_scheduled_due_ms(), Some(1.0));
    for _ in 0..exact_runner::JOURNAL_RING {
        r.log("before the first poll");
    }
    assert!(r.journal_start() > 0);
    let first = next(&mut r, 1.0, 1.0);
    assert!(first.result.unwrap().is_some());
    answer_poll(&mut r);
    let second = next(&mut r, 1.0, 1.0);
    assert!(second.result.unwrap().is_some());
    answer_poll(&mut r);
    assert_eq!(
        (first.occurrence.nominal_ms, second.occurrence.nominal_ms),
        (1.0, 1.0)
    );
    assert_ne!(first.occurrence, second.occurrence);
}

fn deadlines_after_refused_refresh() -> (Option<f64>, Option<f64>) {
    let extra =
        format!("{METER}\n  state valid = 1\n  action fail\n    refresh meter\n    valid = 0");
    let plan = fixture_plan(
        "  task fail mount\n    after(10, fail)\n  task guard when true key=1 / valid\n    after(100, second)",
        &extra,
        "${trace}:${meter}",
    );
    let mut whole = bound_poll(plan.clone(), Some(50.0));
    let mut stepped = bound_poll(plan, Some(50.0));
    whole.set_live_clock(Some(Box::new(|| 10.0)));
    index(&whole, "installing refresh clock").unwrap();
    stepped.set_live_clock(Some(Box::new(|| panic!("step sampled the host clock"))));
    index(&stepped, "installing step clock").unwrap();
    assert!(whole.advance_timed(10.0).error.is_some());
    index(&whole, "advancing to refused refresh").unwrap();
    assert!(next(&mut stepped, 10.0, 10.0).result.is_err());
    for r in [&mut whole, &mut stepped] {
        assert!(r.take_requests().is_empty());
        assert_eq!(r.slot("valid"), Some(&Value::Number(1.0)));
    }
    (whole.timer_wake_ms(), stepped.next_scheduled_due_ms())
}

#[test]
fn a_refused_refresh_currently_moves_the_poll_to_60_ms() {
    assert_eq!(deadlines_after_refused_refresh(), (Some(60.0), Some(60.0)));
}

#[test]
#[ignore = "awaited: a refused timer restores another source's poll deadline"]
fn a_refused_refresh_does_not_postpone_another_sources_poll() {
    assert_eq!(deadlines_after_refused_refresh(), (Some(50.0), Some(50.0)));
}

#[test]
fn a_poll_observed_after_its_due_time_stays_pending_before_the_cutoff() {
    let mut a = polling();
    let mut b = polling();
    a.set_live_clock(Some(Box::new(|| 60.0)));
    index(&a, "installing poll clock").unwrap();
    b.set_live_clock(Some(Box::new(|| {
        panic!("an explicit step reads no host clock")
    })));
    index(&b, "installing step clock").unwrap();
    assert_eq!(b.next_scheduled_due_ms(), Some(40.0));
    let timer = next(&mut b, 49.0, 60.0);
    assert_eq!(
        timer.occurrence.source,
        ScheduledSource::Timer {
            row: 0,
            generation: 0
        }
    );
    assert_eq!(
        (timer.occurrence.nominal_ms, timer.observed_ms),
        (40.0, 60.0)
    );
    assert_eq!(b.slot("trace"), Some(&Value::Number(1.0)));
    assert_eq!(b.next_scheduled_due_ms(), Some(50.0));
    let before = (b.now_ms(), journal(&b), b.resource("meter").cloned());
    assert!(step(&mut b, 49.0, 60.0).unwrap().is_none());
    assert_eq!(
        (b.now_ms(), journal(&b), b.resource("meter").cloned()),
        before
    );
    assert!(b.take_requests().is_empty());
    let whole = a.advance_timed(60.0);
    index(&a, "advancing to poll").unwrap();
    let poll = next(&mut b, 50.0, 60.0);
    assert!(matches!(
        poll.occurrence.source,
        ScheduledSource::Poll { row: 0, .. }
    ));
    assert_eq!((poll.occurrence.nominal_ms, poll.observed_ms), (50.0, 60.0));
    assert_eq!(whole.receipts.len(), 2);
    assert_eq!(
        timer.result.unwrap(),
        Some(whole.receipts[0].receipt.clone())
    );
    assert_eq!(
        poll.result.unwrap(),
        Some(whole.receipts[1].receipt.clone())
    );
    assert_horizon_journal(&a, &b, &whole);
    assert_eq!(b.next_scheduled_due_ms(), None, "the ask is in flight");
    let [a]: [_; 1] = a.take_requests().try_into().unwrap();
    let [b]: [_; 1] = b.take_requests().try_into().unwrap();
    assert_eq!((a.ticket, a.target), (b.ticket, b.target));
}

#[test]
fn a_seek_takeover_preserves_the_nominal_time_and_uses_takeover_eligibility() {
    let mut r = boot(plan(TIE));
    r.set_live_clock(Some(Box::new(|| 30.0)));
    index(&r, "installing takeover clock").unwrap();
    r.set_live_clock(None);
    index(&r, "seek takeover").unwrap();
    assert_eq!(r.now_ms(), 30.0);
    assert_eq!(r.next_scheduled_due_ms(), Some(30.0));
    assert!(step(&mut r, 10.0, 35.0).unwrap().is_none());
    let step = next(&mut r, 30.0, 35.0);
    assert_eq!((step.occurrence.nominal_ms, step.observed_ms), (10.0, 30.0));
    assert_eq!(
        step.occurrence.source,
        ScheduledSource::Timer {
            row: 0,
            generation: 0
        }
    );
    assert!(step.result.unwrap().is_some());
    assert_eq!(r.next_scheduled_due_ms(), Some(30.0));
}

#[test]
fn two_beats_of_one_arm_have_different_occurrence_identities() {
    let mut r = boot(plan("  task a mount\n    every(10, second)"));
    let first = next(&mut r, 20.0, 10.0);
    let second = next(&mut r, 20.0, 20.0);
    assert_eq!(first.occurrence.source, second.occurrence.source);
    assert_ne!(first.occurrence, second.occurrence);
    assert_eq!(
        (first.occurrence.nominal_ms, second.occurrence.nominal_ms),
        (10.0, 20.0)
    );
}

#[test]
fn gated_edits_between_steps_match_the_advance() {
    use std::fmt::Write;

    let mut schedules = 0;
    for rows in [8, 64, 512] {
        let mut tasks = String::new();
        for row in 0..rows - 4 {
            if row == (rows - 4) / 2 {
                tasks.push_str(concat!(
                    "  task settled mount\n    after(1, second)\n",
                    "  task keyed when gate key=revision\n    after(10, second)\n",
                    "  task proposed when extra\n    after(1, second)\n",
                    "  task stable when true key=revision\n    after(1000, second)\n",
                ));
            }
            writeln!(tasks, "  task idle{row} mount\n    after(1000, second)").unwrap();
        }
        let plan = fixture_with_view(
            &tasks,
            concat!(
                "  state valid = 1\n",
                "  state extra = false\n",
                "  action refuse_after_gate\n",
                "    gate = false\n",
                "    extra = true\n",
                "    revision = revision + 1\n",
                "    valid = 0",
            ),
            r#"    column
      text `${trace}`
      for item in range(1 / valid) key=item
        text "valid""#,
        );
        assert_eq!(plan.timers.len(), rows);
        let mut whole = boot(plan.clone());
        let mut stepped = boot(plan);

        let first = whole.advance_timed(1.0);
        index(&whole, "advancing to first firing").unwrap();
        assert_eq!(first.receipts.len(), 1);
        assert_eq!(
            next(&mut stepped, 1.0, 1.0).result.unwrap(),
            Some(first.receipts[0].receipt.clone())
        );
        for (at, action, due) in [
            (1.0, "first", 11.0),
            (2.0, "cancel", 1000.0),
            (3.0, "first", 13.0),
            (4.0, "rekey", 14.0),
        ] {
            for runner in [&mut whole, &mut stepped] {
                assert!(runner.advance_timed(at).receipts.is_empty());
                index(runner, "advancing between gate edits").unwrap();
            }
            let mut receipts = Vec::new();
            for runner in [&mut whole, &mut stepped] {
                receipts.push(runner.act(action, vec![]).unwrap());
                index(runner, action).unwrap();
            }
            assert_eq!(receipts[0], receipts[1]);
            assert_eq!(stepped.next_scheduled_due_ms(), Some(due));
            assert_eq!(state(&whole), state(&stepped));
            assert_eq!(operation_journal(&whole), operation_journal(&stepped));
        }
        for runner in [&mut whole, &mut stepped] {
            assert!(runner.advance_timed(5.0).receipts.is_empty());
            index(runner, "advancing before refused gate edit").unwrap();
        }
        let before = state(&stepped);
        let error = whole.act("refuse_after_gate", vec![]).unwrap_err();
        index(&whole, "rolling back the advance gate edit").unwrap();
        let stepped_error = stepped.act("refuse_after_gate", vec![]).unwrap_err();
        index(&stepped, "rolling back the stepped gate edit").unwrap();
        assert_eq!(format!("{error:?}"), format!("{stepped_error:?}"));
        assert_eq!(state(&stepped), before);
        assert_eq!(state(&whole), before);
        assert_eq!(operation_journal(&whole), operation_journal(&stepped));
        assert_eq!(stepped.next_scheduled_due_ms(), Some(14.0));
        assert_eq!(stepped.slot("extra"), Some(&Value::Bool(false)));

        let at = 14.0;
        let a = whole.advance_timed(at);
        index(&whole, "advancing to rekeyed firing").unwrap();
        let b = next(&mut stepped, at, at);
        assert_eq!(a.receipts.len(), 1);
        assert_eq!(b.result.unwrap(), Some(a.receipts[0].receipt.clone()));
        assert_eq!(state(&whole), state(&stepped));
        assert_eq!(operation_journal(&whole), operation_journal(&stepped));
        assert_eq!(stepped.next_scheduled_due_ms(), Some(1000.0));
        schedules += 1;
    }
    assert_eq!(schedules, 3);
}

#[test]
fn earlier_poll_deadline_and_timer_priority_depend_on_the_cutoff() {
    let mut r = horizon_runner("  task timer mount\n    after(10, refuse)", Some(9.0));
    assert_eq!(r.next_scheduled_due_ms(), Some(9.0));
    let mut narrow = horizon_runner("  task timer mount\n    after(10, refuse)", Some(9.0));
    assert!(matches!(
        next(&mut narrow, 9.0, 9.0).occurrence.source,
        ScheduledSource::Poll { row: 0, .. }
    ));
    let wide = next(&mut r, 10.0, 10.0);
    assert!(matches!(
        wide.occurrence.source,
        ScheduledSource::Timer { row: 0, .. }
    ));
    assert!(wide.result.is_err());
    assert!(r.take_requests().is_empty());
}

#[test]
fn poll_firing_identity_follows_the_journal_position() {
    let mut a = horizon_runner("", Some(9.0));
    let mut b = horizon_runner("", Some(9.0));
    b.log("an unrelated observation");
    let a = next(&mut a, 9.0, 9.0).occurrence;
    let b = next(&mut b, 9.0, 9.0).occurrence;
    let ScheduledSource::Poll {
        row: ra,
        firing: fa,
    } = a.source
    else {
        panic!("poll")
    };
    let ScheduledSource::Poll {
        row: rb,
        firing: fb,
    } = b.source
    else {
        panic!("poll")
    };
    assert_eq!((ra, a.nominal_ms), (rb, b.nominal_ms));
    assert_eq!(fa + 1, fb);
}

#[test]
fn late_live_advance_polls_beyond_the_eligibility_cutoff() {
    let mut whole = polling();
    let mut step = polling();
    whole.set_live_clock(Some(Box::new(|| 60.0)));
    index(&whole, "installing late poll clock").unwrap();
    step.set_live_clock(Some(Box::new(|| panic!("step sampled the clock"))));
    index(&step, "installing step clock").unwrap();
    let a = whole.advance_timed(49.0);
    index(&whole, "advancing to late poll").unwrap();
    let timer = next(&mut step, 49.0, 60.0);
    assert_eq!(timer.result.unwrap(), Some(a.receipts[0].receipt.clone()));
    assert_eq!(a.receipts.len(), 2);
    assert_eq!(whole.take_requests().len(), 1);
    assert!(self::step(&mut step, 49.0, 60.0).unwrap().is_none());
    assert!(step.take_requests().is_empty());
    assert_eq!(step.next_scheduled_due_ms(), Some(50.0));
}

#[test]
fn an_observed_wait_enters_before_its_cap_in_row_order() {
    let plan = plan(concat!(
        "  task idle mount\n    after(8, second, wait=idle, max=20)\n",
        "  task first mount\n    after(8, first, wait=scrollend, max=20)\n",
        "  task second mount\n    after(8, second, wait=scrollend, max=10)"
    ));
    let mut r = boot(plan);
    r.set_live_clock(Some(Box::new(|| 8.0)));
    index(&r, "installing wait clock").unwrap();
    r.hold_waits(WaitKinds::ALL);
    index(&r, "holding observed waits").unwrap();
    assert_eq!(r.next_scheduled_due_ms(), Some(18.0));
    assert!(step(&mut r, 8.0, 8.0).unwrap().is_none());
    let combined = WaitKinds::SCROLLEND.union(WaitKinds::IDLE);
    for trace in [1.0, 12.0] {
        let admitted = r.release_waits(combined, 8.0);
        index(&r, "releasing scroll-end wait").unwrap();
        assert!(admitted.advanced.error.is_none());
        assert_eq!(admitted.advanced.receipts.len(), 1);
        assert_eq!(r.slot("trace"), Some(&Value::Number(trace)));
    }
    assert_eq!(r.next_scheduled_due_ms(), Some(28.0));
    assert_eq!(
        r.release_waits(WaitKinds::IDLE, 8.0)
            .advanced
            .receipts
            .len(),
        1
    );
    index(&r, "releasing observed idle wait").unwrap();
    assert_eq!(r.slot("trace"), Some(&Value::Number(122.0)));
}

fn script<const N: usize>(
    runner: &mut Runner<ClockSource>,
    samples: [f64; N],
) -> Rc<RefCell<Vec<f64>>> {
    let reads = Rc::new(RefCell::new(Vec::new()));
    let recorded = reads.clone();
    let mut samples = samples.into_iter();
    runner.set_live_clock(Some(Box::new(move || {
        let sample = samples.next().expect("unexpected live clock read");
        recorded.borrow_mut().push(sample);
        sample
    })));
    index(runner, "installing scripted clock").unwrap();
    reads
}

pub(super) fn live_rekey(
    cutoff: f64,
    start: f64,
    end: f64,
    setup: impl FnOnce(&mut Runner<ClockSource>),
) -> Result<(), String> {
    let later = if cutoff == 100.0 {
        "  task ordinary mount\n    after(80, second)"
    } else {
        ""
    };
    let mut runner = boot(fixture_plan(
        &format!("  task keyed when true key=revision\n    every(10, tick)\n{later}"),
        "  action tick\n    revision = revision + 1\n    seen = performanceNow()",
        "${revision}",
    ));
    let reads = script(&mut runner, [start, end]);
    setup(&mut runner);
    let fired = runner.advance_one_timed(cutoff);
    assert!(fired.error.is_none(), "{:?}", fired.error);
    assert_eq!(fired.receipts.len(), 1);
    assert_eq!(fired.receipts[0].at_ms, end);
    assert_eq!(runner.slot("revision"), Some(&Value::Number(1.0)));
    assert_eq!(runner.slot("seen"), Some(&Value::Number(start)));
    assert_eq!(*reads.borrow(), [start, end]);
    assert_eq!(runner.tasks()[0].1, Some(end + 10.0));
    index(&runner, "live keyed repeat completion")?;
    if cutoff == 100.0 {
        assert_eq!(runner.next_scheduled_due_ms(), Some(80.0));
        let step = next(&mut runner, cutoff, end);
        assert_eq!(
            step.occurrence.source,
            ScheduledSource::Timer {
                row: 1,
                generation: 0
            }
        );
        assert_eq!(step.occurrence.nominal_ms, 80.0);
        assert!(step.result.unwrap().is_some());
        assert_eq!(runner.slot("trace"), Some(&Value::Number(2.0)));
    } else {
        assert_eq!(runner.next_scheduled_due_ms(), Some(30.0));
        assert!(step(&mut runner, 25.0, 25.0).unwrap().is_none());
    }
    assert_eq!(runner.next_scheduled_due_ms(), Some(end + 10.0));
    assert_eq!(*reads.borrow(), [start, end]);
    Ok(())
}

#[test]
fn a_live_keyed_repeat_reindexes_after_its_callback() {
    let failures: Vec<_> = [(20.0, 15.0, 20.0), (100.0, 50.0, 100.0)]
        .into_iter()
        .filter_map(|(cutoff, start, end)| live_rekey(cutoff, start, end, |_| {}).err())
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

pub(super) fn carried_one_shot(setup: impl FnOnce(&mut Runner<ClockSource>)) -> Result<(), String> {
    let plan = plan("  task once mount\n    after(10, first)");
    let mut runner = boot(plan.clone());
    assert!(next(&mut runner, 10.0, 10.0).result.unwrap().is_some());
    assert_eq!(runner.tasks()[0].1, None);
    setup(&mut runner);
    let carried = runner.carry();
    index(&runner, "carrying spent one-shot")?;
    let mut reloaded = Runner::boot_carrying(
        plan,
        ClockSource,
        Kernel::with_monospace(),
        &carried,
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(reloaded.tasks()[0].1, None);
    index(&reloaded, "rebooting spent one-shot")?;
    assert_eq!(reloaded.next_scheduled_due_ms(), None);
    assert!(step(&mut reloaded, 20.0, 20.0).unwrap().is_none());
    assert_eq!(reloaded.slot("trace"), Some(&Value::Number(1.0)));
    Ok(())
}

#[test]
fn a_spent_one_shot_stays_spent_through_reboot() {
    carried_one_shot(|_| {}).unwrap();
}

#[test]
fn a_refused_keyed_repeat_keeps_its_next_beat() {
    let mut runner = boot(fixture_with_view(
        "  task keyed when true key=revision\n    every(10, bad)",
        "  state valid = 1\n  action bad\n    revision = revision + 1\n    valid = 0",
        "    column\n      for item in range(1 / valid) key=item\n        text `valid`",
    ));
    let reads = script(&mut runner, [15.0, 20.0]);
    let fired = runner.advance_one_timed(20.0);
    assert!(fired.error.is_some());
    assert!(fired.receipts.is_empty());
    index(&runner, "refusing keyed repeat callback").unwrap();
    assert_eq!(*reads.borrow(), [15.0, 20.0]);
    assert_eq!(runner.slot("revision"), Some(&Value::Number(0.0)));
    assert_eq!(runner.slot("valid"), Some(&Value::Number(1.0)));
    assert_eq!(runner.next_scheduled_due_ms(), Some(30.0));
    let refused = next(&mut runner, 30.0, 30.0);
    assert_eq!(
        refused.occurrence.source,
        ScheduledSource::Gate {
            row: 0,
            generation: 1
        }
    );
    assert_eq!(refused.occurrence.nominal_ms, 30.0);
    assert!(refused.result.is_err());
    assert_eq!(runner.next_scheduled_due_ms(), Some(40.0));
}

#[test]
fn presented_frames_and_native_fires_update_their_rows() {
    let mut runner = boot(plan(concat!(
        "  task screen mount\n    every(frame, first)\n",
        "  task native mount\n    after(10, second)",
    )));
    runner.present_frames(true);
    index(&runner, "selecting presented frames").unwrap();
    runner.use_native_timers(true);
    index(&runner, "selecting native timers").unwrap();
    runner.set_live_clock(Some(Box::new(|| 10.0)));
    index(&runner, "installing native clock").unwrap();
    let scope = runner.completion_scope();
    let timer = runner.native_timers().pop().unwrap();
    let stale = runner
        .fire_native_timer(&scope, timer.index, timer.generation + 1, 10.0)
        .unwrap();
    index(&runner, "rejecting a stale native fire").unwrap();
    assert!(stale.receipts.is_empty());
    assert_eq!(runner.native_timers(), std::slice::from_ref(&timer));
    let fired = runner
        .fire_native_timer(&scope, timer.index, timer.generation, 10.0)
        .unwrap();
    index(&runner, "firing a native one-shot").unwrap();
    assert!(fired.error.is_none());
    assert_eq!(fired.receipts.len(), 1);
    assert!(runner.native_timers().is_empty());
    assert_eq!(runner.slot("trace"), Some(&Value::Number(2.0)));

    let frame = runner.frame(10.0);
    index(&runner, "presenting a frame").unwrap();
    assert!(frame.error.is_none());
    assert_eq!(frame.receipts.len(), 1);
    assert_eq!(runner.slot("trace"), Some(&Value::Number(21.0)));
}
