use exact_kernel::{CommitReceipt, Kernel};
use exact_plan::{builder::PlanBuilder, generated::SourcesId, Plan, Value};
use exact_runner::{
    Advanced, Outcome, Response, Runner, RunnerError, ScheduledSource, ScheduledStep, WaitKinds,
    MAX_CLOCK_MS,
};
use std::{cell::RefCell, rc::Rc};

fn plan(tasks: &str) -> Plan {
    fixture_plan(tasks, "", "${trace}")
}

fn fixture_plan(tasks: &str, extra: &str, text: &str) -> Plan {
    contract::compile(&format!(
        "component App\n  state trace = 0 persist\n  state seen = 0\n  state gate = false\n  state revision = 0\n  state divisor = 0\n  action first\n    trace = trace * 10 + 1\n    seen = performanceNow()\n    gate = true\n  action second\n    trace = trace * 10 + 2\n    seen = performanceNow()\n  action cancel\n    gate = false\n  action rekey\n    revision = revision + 1\n  action refuse\n    gate = false\n    trace = trace + 1 / divisor\n{extra}\n{tasks}\n  view\n    text `{text}`\n"
    ))
    .unwrap()
}

fn boot(plan: Plan) -> Runner<()> {
    Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/").unwrap()
}

fn state(r: &Runner<()>) -> (f64, Vec<(String, Option<f64>)>, Vec<Value>, u64) {
    (
        r.now_ms(),
        r.tasks(),
        ["trace", "seen", "gate", "revision", "divisor"]
            .map(|slot| r.slot(slot).unwrap().clone())
            .to_vec(),
        r.kernel().epoch(),
    )
}

fn journal(r: &Runner<()>) -> Vec<String> {
    r.journal().map(str::to_owned).collect()
}

fn operation_journal(r: &Runner<()>) -> Vec<String> {
    journal(r)
        .into_iter()
        .filter(|line| !line.contains(" advance → "))
        .collect()
}

fn assert_horizon_journal(whole: &Runner<()>, stepped: &Runner<()>, advance: &Advanced) {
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

fn next(r: &mut Runner<()>, cutoff_ms: f64, observed_ms: f64) -> ScheduledStep {
    r.step_scheduled(cutoff_ms, observed_ms).unwrap().unwrap()
}

fn timed(r: &Runner<()>, a: &Advanced) -> Vec<(f64, CommitReceipt)> {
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
        step: impl Fn(&mut Runner<()>, f64, f64) -> ScheduledStep,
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
        }
        if matches!(self, Self::CappedWaitTie) {
            for r in [&mut whole, &mut stepped] {
                r.hold_waits(WaitKinds::IDLE);
                assert_eq!(r.waits().idle.due_ms, Some(due - 1.0));
            }
        }
        if matches!(self, Self::TakeoverRefusal) {
            for r in [&mut whole, &mut stepped] {
                r.set_live_clock(Some(Box::new(move || cutoff)));
                r.set_live_clock(None);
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
        let request = |mut r: exact_runner::RequestOut| {
            let has_module = r.request.module.take().is_some();
            (r, has_module)
        };
        let expected_requests: Vec<_> = whole.take_requests().into_iter().map(request).collect();
        let actual_requests: Vec<_> = stepped.take_requests().into_iter().map(request).collect();
        assert_eq!(
            expected_requests.len(),
            requests,
            "{self:?} oracle requests"
        );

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
            (writes == stepped.take_store_writes(), "persisted writes"),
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
        r.set_live_clock(Some(Box::new(move || cutoff)));
        let refused = next(r, cutoff, cutoff);
        r.set_live_clock(None);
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
                let samples = Rc::new(RefCell::new(Vec::new()));
                if live {
                    let samples = samples.clone();
                    a.set_live_clock(Some(Box::new(move || {
                        let mut read = samples.borrow_mut();
                        let at = if read.len() < 2 {
                            f64::from(deadline)
                        } else {
                            horizon
                        };
                        read.push(at);
                        at
                    })));
                    b.set_live_clock(Some(Box::new(|| panic!("step samples the live clock"))));
                    if fixture == "wait" {
                        a.hold_waits(WaitKinds::ALL);
                        b.hold_waits(WaitKinds::ALL);
                    }
                }
                let whole = a.advance_timed(horizon);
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
                if live {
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
    replay.set_live_clock(Some(Box::new(|| 30.0)));
    let before = (state(&r), journal(&r), r.next_scheduled_due_ms());
    assert_eq!(before.2, Some(10.0));
    assert!(r.step_scheduled(9.0, 30.0).unwrap().is_none());
    assert_eq!(before, (state(&r), journal(&r), r.next_scheduled_due_ms()));

    let mut first = next(&mut r, 20.0, 30.0);
    match seed {
        Some(Seed::TwoOccurrences) => {
            next(&mut r, 20.0, 30.0);
        }
        Some(Seed::CutoffAsNominal) => first.occurrence.nominal_ms = 20.0,
        Some(Seed::SampleClock) => {
            r.set_live_clock(None);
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
        r.step_scheduled(f64::NAN, 10.0),
        Err(RunnerError::NonFiniteClock)
    ));
    assert!(matches!(
        r.step_scheduled(10.0, MAX_CLOCK_MS.next_up()),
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
    assert_eq!(
        r.next_scheduled_due_ms(),
        Some(exact_runner::frame_at_or_after(10.0))
    );
    r.act("cancel", vec![]).unwrap();
    let before = (state(&r), journal(&r));
    assert!(r.step_scheduled(100.0, 100.0).unwrap().is_none());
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

    let step = next(&mut r, 10.0, 10.0);
    assert_eq!(step.observed_ms, 10.0);
    assert!(step.result.unwrap().is_some());
    let legacy = r.advance_timed(10.0);
    assert!(legacy.error.is_none());
    assert_eq!(legacy.receipts.len(), 1);
    assert!(legacy.now_ms >= 20.0);
    assert_eq!(r.slot("trace"), Some(&Value::Number(12.0)));
    assert_eq!(r.next_scheduled_due_ms(), None);
}

fn bound_poll(plan: Plan, period: Option<f64>) -> Runner<()> {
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
    assert!(r.apply_announced().1.is_none());
    answer_poll(&mut r);
    r
}

fn answer_poll(r: &mut Runner<()>) {
    let [request]: [_; 1] = r.take_requests().try_into().unwrap();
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
}

const METER: &str = "  resource meter = readMeter() as shape number else empty()";

fn horizon_runner(tasks: &str, period: Option<f64>) -> Runner<()> {
    let plan = if period.is_some() {
        fixture_plan(tasks, METER, "${trace}:${meter}")
    } else {
        plan(tasks)
    };
    bound_poll(plan, period)
}

fn polling() -> Runner<()> {
    horizon_runner("  task timer mount\n    after(40, first)", Some(50.0))
}

#[test]
fn a_poll_below_clock_resolution_has_distinct_firings() {
    let mut r = horizon_runner("", Some(1e-17));
    assert!(r.advance_timed(1.0).error.is_none());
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

#[test]
#[ignore = "awaited: a refused timer restores another source's poll deadline"]
fn a_refused_refresh_does_not_postpone_another_sources_poll() {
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
    stepped.set_live_clock(Some(Box::new(|| panic!("step sampled the host clock"))));
    assert!(whole.advance_timed(10.0).error.is_some());
    assert!(next(&mut stepped, 10.0, 10.0).result.is_err());
    for r in [&mut whole, &mut stepped] {
        assert!(r.take_requests().is_empty());
        assert_eq!(r.slot("valid"), Some(&Value::Number(1.0)));
    }
    assert_eq!(whole.timer_wake_ms(), stepped.next_scheduled_due_ms());
    assert_eq!(stepped.next_scheduled_due_ms(), Some(50.0));
}

#[test]
fn a_poll_observed_after_its_due_time_stays_pending_before_the_cutoff() {
    let mut a = polling();
    let mut b = polling();
    a.set_live_clock(Some(Box::new(|| 60.0)));
    b.set_live_clock(Some(Box::new(|| {
        panic!("an explicit step reads no host clock")
    })));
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
    assert!(b.step_scheduled(49.0, 60.0).unwrap().is_none());
    assert_eq!(
        (b.now_ms(), journal(&b), b.resource("meter").cloned()),
        before
    );
    assert!(b.take_requests().is_empty());
    let whole = a.advance_timed(60.0);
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
    r.set_live_clock(None);
    assert_eq!(r.now_ms(), 30.0);
    assert_eq!(r.next_scheduled_due_ms(), Some(30.0));
    assert!(r.step_scheduled(10.0, 35.0).unwrap().is_none());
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
