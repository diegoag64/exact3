use super::*;
use exact_engine_api::reply_authority::Comparison;

type TestEngine = Interim<CapturedInputs<true, true>>;

fn boot(session: u64, retained: usize) -> (TestEngine, u64, u32, Node) {
    let app = tempfile::tempdir().unwrap();
    let source = app.path().join("app.contract");
    let mut contract = r#"component App
  state count = 0
  action add
    count = count + 1
  task timer mount
    after(10, add)
  view
    column
      button "Add" press=add testId="add"
"#
    .to_owned();
    for _ in 0..retained {
        contract.push_str("      text \"retained\"\n");
    }
    std::fs::write(&source, contract).unwrap();
    let mut engine = TestEngine::from_captured_app(&source, session).unwrap();
    engine.open("/").unwrap();
    let revision = engine.take_revision().unwrap().unwrap();
    let h = revision.header;
    let mut shown = exact_scene::Snapshot::default();
    shown.apply(&revision).unwrap();
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    let Answered::Node(Some(node)) = engine
        .sync(Question::Find {
            test_id: "add".into(),
        })
        .unwrap()
    else {
        panic!("the button is mounted");
    };
    (
        engine,
        h.revision,
        shown.item(node).unwrap().node.generation,
        node,
    )
}

fn mutate(
    field: Comparison,
    construction: &mut Construction,
    foreign: reply_authority::ReplyStamp,
) -> Verdict {
    match field {
        Comparison::Session => {
            construction.session += 1;
            Verdict::WrongSession
        }
        Comparison::Generation => {
            construction.generation += 1;
            Verdict::StaleGeneration
        }
        Comparison::Stamp => {
            construction.stamp = foreign;
            Verdict::StaleGeneration
        }
        Comparison::Owner => unreachable!("the owner belongs to the clock's arm"),
    }
}

fn wake(engine: &mut TestEngine, arm: ArmedDeadline) -> Verdict {
    let posted = engine.post_deadline(arm, arm.time.at_ms);
    if posted == Verdict::Queued {
        engine.run()
    } else {
        posted
    }
}

fn press_shown(
    engine: &mut TestEngine,
    identity: ShownIdentity,
    revision: u64,
    generation: u32,
    node: Node,
) -> Verdict {
    let verdict = engine.post_shown(identity, revision, generation, Event::Press { node });
    if verdict == Verdict::Queued {
        engine.run()
    } else {
        verdict
    }
}

#[test]
fn each_clock_and_shown_authority_comparison_is_required() {
    for clock in [false, true] {
        for field in [
            Comparison::Session,
            Comparison::Generation,
            Comparison::Stamp,
            Comparison::Owner,
        ] {
            if !clock && field == Comparison::Owner {
                continue;
            }
            let (mut engine, revision, generation, node) = boot(7, 8);
            let (mut other, ..) = boot(7, 8);
            let stamp = other.shown_identity().construction.stamp;
            let (arm, shown, expected) = if clock {
                let mut arm = engine.armed_deadline().unwrap();
                let verdict = if field == Comparison::Owner {
                    arm.owner += 1;
                    Verdict::OwnerGone
                } else {
                    mutate(field, &mut arm.construction, stamp)
                };
                (Some(arm), None, verdict)
            } else {
                let mut identity = engine.shown_identity();
                let verdict = mutate(field, &mut identity.construction, stamp);
                (None, Some(identity), verdict)
            };
            let admit = |engine: &mut TestEngine| match arm {
                Some(arm) => wake(engine, arm),
                None => press_shown(engine, shown.unwrap(), revision, generation, node),
            };
            let before = engine.turns(0);
            assert_eq!(admit(&mut engine), expected);
            assert_eq!(engine.turns(0), before);
            assert_eq!(engine.state(&["count".into()]).unwrap(), ["0"]);
            assert!(engine.take_revision().unwrap().is_none());

            engine.replies.as_deref_mut().unwrap().omit = Some(field);
            let seeded = admit(&mut engine);
            println!("clock={clock} skip {field:?}: expected {expected:?}, seed gives {seeded:?}");
            assert_eq!(seeded, Verdict::Accepted);
            assert_eq!(engine.state(&["count".into()]).unwrap(), ["1"]);
        }
    }
}

#[test]
fn seeded_active_arm_accepts_a_wake_after_hide() {
    let source = r#"component App
  state visible = true
  state count = 0
  action hide
    visible = false
  action add
    count = count + 1
  task timer when visible
    after(10, add)
  view
    button "Hide" press=hide testId="hide"
"#;
    let app = tempfile::tempdir().unwrap();
    let entry = app.path().join("app.contract");
    std::fs::write(&entry, source).unwrap();
    for seed in [false, true] {
        let mut engine = TestEngine::from_captured_app(&entry, 7).unwrap();
        engine.open("/").unwrap();
        let arm = engine.armed_deadline().unwrap();
        let Answered::Node(Some(node)) = engine
            .sync(Question::Find {
                test_id: "hide".into(),
            })
            .unwrap()
        else {
            panic!("the hide button is mounted");
        };
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        assert_eq!(engine.deadline(), None);
        let before = engine.turns(0).len();
        if seed {
            engine
                .replies
                .as_mut()
                .unwrap()
                .clock
                .arm_mut()
                .unwrap()
                .keep_retired_lease(arm);
        }
        let verdict = wake(&mut engine, arm);
        println!("retain retired active flag={seed}: {verdict:?}");
        assert_eq!(
            verdict,
            if seed {
                Verdict::Accepted
            } else {
                Verdict::OwnerGone
            }
        );
        assert_eq!(engine.turns(0).len(), before + usize::from(seed));
        assert_eq!(engine.state(&["count".into()]).unwrap(), ["0"]);
    }
}

#[test]
fn captured_input_checks_at_most_one_owner_and_four_fields_per_door() {
    for retained in [8, 64] {
        for clock in [false, true] {
            for seed in [false, true] {
                if seed && !clock {
                    continue;
                }
                let (mut e, revision, generation, node) = boot(7, retained);
                let arm = clock.then(|| e.armed_deadline().unwrap());
                let shown = (!clock).then(|| e.shown_identity());
                e.replies.as_mut().unwrap().read_owner_twice = seed;
                let start = std::time::Instant::now();
                let verdict = match arm {
                    Some(arm) => wake(&mut e, arm),
                    None => press_shown(&mut e, shown.unwrap(), revision, generation, node),
                };
                assert_eq!(verdict, Verdict::Accepted);
                let cost = e.replies.as_ref().unwrap().input_cost.get();
                println!(
                    "{retained} retained, clock={clock}, seed={seed}: {cost:?}, {:?}",
                    start.elapsed()
                );
                let in_bound = |[fields, owners]: [usize; 2]| {
                    fields <= if clock { 5 } else { 3 } && owners <= if clock { 2 } else { 0 }
                };
                assert_eq!(in_bound(cost), !seed);
                assert_eq!(
                    cost,
                    if clock {
                        [5, if seed { 4 } else { 2 }]
                    } else {
                        [3, 0]
                    }
                );
            }
        }
    }
}

#[test]
fn captured_wake_reserves_an_unambiguous_fifo_slot_with_one_queue_scan() {
    use super::input::{QueueSeed, WAKE_TAG};
    for queued in [1, 8] {
        for seed in [
            None,
            Some(QueueSeed::ReuseRawTag),
            Some(QueueSeed::ScanTwice),
        ] {
            let (mut e, ..) = boot(7, queued * 8);
            assert_eq!(e.live_clock(Box::new(|| 0.)), Verdict::Accepted);
            e.replies.as_deref_mut().unwrap().queue_seed = seed;
            let raw = Event::Clock {
                by_ms: Some(f64::from_bits(WAKE_TAG)),
            };
            for _ in 0..queued {
                assert_eq!(e.post(raw.clone()), Verdict::Queued);
            }
            let arm = e.armed_deadline().unwrap();
            let start = std::time::Instant::now();
            assert_eq!(e.post_deadline(arm, arm.time.at_ms), Verdict::Queued);
            let elapsed = start.elapsed();
            assert_eq!(e.post(raw), Verdict::AppRefused);

            let borrowed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                e.posted().clear();
            }));
            assert!(
                borrowed.is_err(),
                "a wake reservation protects its queued event"
            );
            let visits = e.replies.as_ref().unwrap().queue_visits;
            assert_eq!(visits <= queued, seed != Some(QueueSeed::ScanTwice));
            let verdict = e.run();
            let aliases = seed == Some(QueueSeed::ReuseRawTag);
            assert_eq!(
                verdict,
                if aliases {
                    Verdict::Accepted
                } else {
                    Verdict::AppRefused
                }
            );
            for _ in 1..queued {
                assert_eq!(e.run(), Verdict::AppRefused);
            }
            assert_eq!(
                e.run(),
                if aliases {
                    Verdict::AppRefused
                } else {
                    Verdict::Accepted
                }
            );
            assert_eq!(e.run(), Verdict::Idle);
            assert!(e.posted().is_empty());
            assert_eq!(e.state(&["count".into()]).unwrap(), ["1"]);
            println!("queue={queued} seed={seed:?} visits={visits} first={verdict:?} {elapsed:?}");
        }
    }
}

fn captured_shown_transfer(retained: usize, move_captured: bool) -> Result<(), Verdict> {
    let (mut first, revision, generation, node) = boot(7, retained);
    let (mut second, second_revision, second_generation, second_node) = boot(7, retained);
    assert_eq!(
        (revision, generation, node),
        (second_revision, second_generation, second_node)
    );
    let identity = first.shown_identity();
    assert_eq!(
        first.post_shown(identity, revision, generation, Event::Press { node }),
        Verdict::Queued
    );
    let before = second.turns(0);
    let transferred = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        second.posted().append(if move_captured {
            &mut first.at.queue
        } else {
            first.posted()
        });
    }));
    if transferred.is_ok() {
        let verdict = second.run();
        if verdict != Verdict::Idle {
            assert_eq!(second.state(&["count".into()]).unwrap(), ["1"]);
            return Err(verdict);
        }
    }
    assert_eq!(second.turns(0), before);
    assert_eq!(second.state(&["count".into()]).unwrap(), ["0"]);
    assert_eq!(first.run(), Verdict::Accepted);
    assert_eq!(first.state(&["count".into()]).unwrap(), ["1"]);
    assert!(first.posted().is_empty());

    second.shown_identity();
    second.posted().push_back(Event::Shown {
        revision,
        generation,
        input: Box::new(Event::Press { node }),
    });
    assert_eq!(second.run(), Verdict::WrongSession);
    assert_eq!(second.turns(0), before);
    Ok(())
}

#[test]
fn captured_shown_input_cannot_cross_engine_queues() {
    for retained in [8, 64] {
        let start = std::time::Instant::now();
        assert_eq!(captured_shown_transfer(retained, false), Ok(()));
        assert_eq!(
            captured_shown_transfer(retained, true),
            Err(Verdict::Accepted)
        );
        println!(
            "{retained} retained nodes, seeded transfer runs the foreign handler: {:?}",
            start.elapsed()
        );
    }
}

#[test]
fn foreign_wakes_leave_room_and_an_accepted_press_retires_a_queued_wake() {
    let (mut e, _, _, node) = boot(7, 0);
    let (mut foreign, ..) = boot(8, 0);
    let bad = foreign.armed_deadline().unwrap();
    let arm = e.armed_deadline().unwrap();
    let before = e.turns(0);
    let verdicts: Vec<_> = (0..QUEUE_BOUND)
        .map(|_| e.post_deadline(bad, 10.))
        .collect();
    assert_eq!(verdicts, [Verdict::WrongSession; QUEUE_BOUND]);
    assert_eq!(e.turns(0), before);
    assert_eq!(e.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(e.post_deadline(arm, 10.), Verdict::Queued);
    assert_eq!(e.run(), Verdict::Accepted);
    let pressed = e.turns(0);
    assert_eq!(e.run(), Verdict::OwnerGone);
    assert_eq!(e.turns(0), pressed);
    let fresh = e.armed_deadline().unwrap();
    assert_eq!(wake(&mut e, fresh), Verdict::Accepted);
    assert_eq!(e.state(&["count".into()]).unwrap(), ["2"]);
}

#[test]
fn seeded_foreign_wakes_fill_the_queue_without_post_admission() {
    use super::input::QueueSeed;

    for retained in [8, 64] {
        for seed in [None, Some(QueueSeed::SkipAdmission)] {
            let (mut e, ..) = boot(7, retained);
            let (mut foreign, ..) = boot(8, retained);
            let bad = foreign.armed_deadline().unwrap();
            let good = e.armed_deadline().unwrap();
            e.replies.as_mut().unwrap().queue_seed = seed;
            let start = std::time::Instant::now();
            let verdicts: Vec<_> = (0..QUEUE_BOUND)
                .map(|_| e.post_deadline(bad, 10.))
                .collect();
            let admissible = verdicts == [Verdict::WrongSession; QUEUE_BOUND]
                && e.post_deadline(good, 10.) == Verdict::Queued;
            assert_eq!(admissible, seed.is_none());
            let visits = e.replies.as_ref().unwrap().queue_visits;
            assert_eq!(
                visits,
                if seed.is_some() {
                    (0..QUEUE_BOUND).sum()
                } else {
                    0
                }
            );
            if seed.is_some() {
                assert_eq!(verdicts, [Verdict::Queued; QUEUE_BOUND]);
                assert_eq!(e.post_deadline(good, 10.), Verdict::QueueFull);
            }
            println!(
                "{retained} retained nodes, rejected wakes visit {} queue entries: {:?}",
                visits,
                start.elapsed()
            );
        }
    }
}

#[test]
fn clock_wake_records_callback_samples_without_visiting_retained_nodes() {
    for retained in [8, 64] {
        let (mut live, ..) = boot(7, retained);
        let (mut fresh, ..) = boot(7, retained);
        let mut next_reading = 25.;
        let sample = Box::new(move || {
            let now = next_reading;
            next_reading += 1.;
            now
        });
        assert_eq!(live.live_clock(sample), Verdict::Accepted);
        let arm = live.armed_deadline().unwrap();
        let start = std::time::Instant::now();
        assert_eq!(live.post_deadline(arm, 25.), Verdict::Queued);
        assert_eq!(live.run(), Verdict::Accepted);
        let observed = live.deadline();
        assert_eq!(observed, None);
        let clock = live.turns(1);
        let [Turn {
            cause: Cause::ClockFired(firing),
            ..
        }] = clock.as_slice()
        else {
            panic!("one wake writes one clock firing");
        };
        let tape = firing.live.as_ref().unwrap();
        assert_eq!(tape.cutoff_ms, 10.);
        assert_eq!(tape.samples, [25., 26.]);
        assert_eq!(firing.now_ms, 26.);
        assert_eq!(fresh.replay_clock_step(firing), Verdict::Accepted);
        assert_eq!(fresh.turns(1), clock);
        assert_eq!(fresh.runner.as_ref().unwrap().now_ms(), 26.);

        let (mut seed, ..) = boot(7, retained);
        let mut cutoff_only = firing.as_ref().clone();
        cutoff_only.live = None;
        cutoff_only.now_ms = tape.cutoff_ms;
        assert_eq!(seed.replay_clock_step(&cutoff_only), Verdict::Accepted);
        assert_eq!(seed.runner.as_ref().unwrap().now_ms(), 10.);
        println!(
            "{retained} retained nodes, 2 host samples, cutoff-only replay loses 16 ms: {:?}",
            start.elapsed()
        );
    }
}

#[test]
fn seeded_recording_a_refused_shown_turn_changes_the_journal() {
    let (mut e, revision, generation, node) = boot(7, 8);
    let before = e.turns(0);
    let input = Event::Shown {
        revision: revision + 1,
        generation,
        input: Box::new(Event::Press { node }),
    };
    assert_eq!(e.post(input.clone()), Verdict::Queued);
    assert_eq!(e.run(), Verdict::Dropped);
    assert_eq!(e.turns(0), before);
    assert_eq!(
        e.turn(Cause::Event(input), |_| Verdict::Dropped),
        Verdict::Dropped
    );
    assert_ne!(e.turns(0), before);
    assert_eq!(e.state(&["count".into()]).unwrap(), ["0"]);
}

#[test]
fn companion_admission_reads_three_fields_and_one_target() {
    for retained in [8, 64] {
        for seeded in [false, true] {
            let (mut engine, revision, generation, node) = boot(7, retained);
            let identity = engine.shown_identity();
            let target = exact_scene::Target::new(revision, node, generation);
            let start = std::time::Instant::now();
            let mut resolutions = 0;
            let verdict = engine.dispatch_published_shown(
                identity,
                target,
                Event::Press { node },
                |_, resolved| {
                    let mut read = || {
                        resolutions += 1;
                        (resolved.revision, resolved.node, resolved.generation)
                            == (target.revision, target.node, target.generation)
                    };
                    let current = read();
                    if seeded {
                        assert!(read());
                    }
                    current
                },
            );
            let elapsed = start.elapsed();
            let [fields, owners] = engine.replies.as_ref().unwrap().input_cost.get();
            assert_eq!(verdict, Verdict::Accepted);
            assert_eq!(engine.state(&["count".into()]).unwrap(), ["1"]);
            println!("companion: {retained} retained, {fields} fields, {owners} clock owners, {resolutions} target reads, {elapsed:?}");
            assert_eq!(fields, 3);
            assert_eq!(owners, 0);
            assert_eq!(resolutions <= 1, !seeded);
            assert_eq!(resolutions, 1 + usize::from(seeded));
        }
    }
}

#[test]
fn a_compiled_shown_only_engine_keeps_the_hostless_seek() {
    type Shown = Interim<CapturedInputs<false, true>>;
    let app = tempfile::tempdir().unwrap();
    let source = app.path().join("app.contract");
    std::fs::write(
        &source,
        "component App\n  state count = 0\n  action add\n    count = count + 1\n  task tick mount\n    after(10, add)\n  view\n    text `${count}`\n",
    )
    .unwrap();
    let open = || {
        let mut engine = Shown::from_captured_app(&source, 7).unwrap();
        engine.open("/").unwrap();
        engine
    };
    let seek = |mut engine: Shown| {
        assert_eq!(
            engine.post(Event::Clock { by_ms: Some(10.) }),
            Verdict::Queued
        );
        (engine.run(), engine.state(&["count".into()]).unwrap())
    };
    assert_eq!(seek(open()), (Verdict::Accepted, vec!["1".into()]));

    let mut seed = open();
    seed.input = Shown::host_input::<true>();
    assert_eq!(seek(seed), (Verdict::AppRefused, vec!["0".into()]));
}
