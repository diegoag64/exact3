use super::*;
use exact_engine_api::reply_authority::Comparison;

type TestEngine = Interim<CapturedInputs<true, true>>;

fn boot(session: u64, retained: usize) -> (TestEngine, u64, u32, Node) {
    boot_with(session, retained, TestEngine::from_captured_app)
}

fn boot_with<S: Answering>(
    session: u64,
    retained: usize,
    make: impl FnOnce(&Path, u64) -> Result<Interim<S>, String>,
) -> (Interim<S>, u64, u32, Node)
where
    Interim<S>: Engine,
{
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
      button "Other" press=add testId="other"
"#
    .to_owned();
    for _ in 0..retained {
        contract.push_str("      text \"retained\"\n");
    }
    std::fs::write(&source, contract).unwrap();
    let mut engine = make(&source, session).unwrap();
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
    use super::input::QueueSeed;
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
                by_ms: Some(f64::from_bits(super::input::WAKE_TAG)),
            };
            for _ in 0..queued {
                assert_eq!(e.post(raw.clone()), Verdict::Queued);
            }
            let arm = e.armed_deadline().unwrap();
            let start = std::time::Instant::now();
            assert_eq!(e.post_deadline(arm, arm.time.at_ms), Verdict::Queued);
            let elapsed = start.elapsed();
            assert_eq!(e.post(raw), Verdict::AppRefused);

            assert!(
                matches!(e.take_posted(), Err(Verdict::OutOfOrder)),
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
            assert!(e.posted_is_empty());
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
    let mut transfer = first.take_posted().unwrap();
    if move_captured {
        let event = transfer.events.pop_front().unwrap();
        assert_eq!(second.post(event), Verdict::Queued);
        let verdict = second.run();
        assert_eq!(second.state(&["count".into()]).unwrap(), ["1"]);
        return Err(verdict);
    }
    let Err((Verdict::StaleGeneration, transfer)) = second.restore_posted(transfer) else {
        panic!("another construction must refuse the transfer");
    };
    assert!(first.restore_posted(transfer).is_ok());
    assert_eq!(second.turns(0), before);
    assert_eq!(second.state(&["count".into()]).unwrap(), ["0"]);
    assert_eq!(first.run(), Verdict::Accepted);
    assert_eq!(first.state(&["count".into()]).unwrap(), ["1"]);
    assert!(first.posted_is_empty());

    second.shown_identity();
    second.at.queue.push_back(Event::Shown {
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
        assert_eq!(firing.arrival.map(Arrival::ms), Some(25.));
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
fn a_post_and_its_turn_read_the_clock_once_each_with_no_due_work() {
    for retained in [8, 64] {
        for seeded in [false, true] {
            let (mut engine, _, _, node) = boot(7, retained);
            let reads = std::rc::Rc::new(std::cell::Cell::new(0));
            let host = reads.clone();
            assert_eq!(
                engine.live_clock(Box::new(move || {
                    host.set(host.get() + 1);
                    4.
                })),
                Verdict::Accepted
            );
            let start = std::time::Instant::now();
            if seeded {
                engine.runner.as_mut().unwrap().read_live_clock();
            }
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            assert_eq!(engine.state(&["count".into()]).unwrap(), ["1"]);
            let within_bound = reads.get() <= 2;
            assert_eq!(within_bound, !seeded, "{retained} retained nodes");
            println!(
                "{retained} retained nodes, {} samples, bound 2, seed {seeded}: {:?}",
                reads.get(),
                start.elapsed()
            );
        }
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
            println!(
                "companion: {retained} retained, {fields} fields, {owners} clock owners, {resolutions} target reads, {elapsed:?}"
            );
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

#[derive(Clone, Copy)]
enum TransferSeed {
    Reorder,
    DropLast,
    Restamp,
    ScanTwice,
}

fn posted_trace(
    queued: usize,
    read: bool,
    seed: Option<TransferSeed>,
) -> Result<(Vec<Turn>, usize), &'static str> {
    let (mut engine, revision, generation, node) = boot(7, 8);
    let calls = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = calls.clone();
    assert_eq!(
        engine.live_clock(Box::new(move || {
            count.set(count.get() + 1);
            0.
        })),
        Verdict::Accepted
    );
    let shown = engine.shown_identity();
    let press = Event::Press { node };
    assert_eq!(
        engine.post_shown_at(shown, revision, generation, press.clone(), 1.),
        Verdict::Queued
    );
    assert_eq!(engine.post_at(Event::Back, 0.), Verdict::AppRefused);
    assert_eq!(
        engine.post_at(Event::Back, f64::INFINITY),
        Verdict::AppRefused
    );
    assert_eq!(engine.post_at(Event::Back, f64::NAN), Verdict::AppRefused);
    assert_eq!(engine.post_at(Event::Back, f64::MAX), Verdict::AppRefused);
    for time in 2..=queued {
        assert_eq!(engine.post_at(press.clone(), time as f64), Verdict::Queued);
    }
    if read {
        assert_eq!(engine.posted_len(), queued);
        assert!(!engine.posted_is_empty());
        assert!(!engine.posted_field_edit(exact_scene::Target::new(revision, node, generation)));
    }

    let start = std::time::Instant::now();
    let mut carrier = engine.take_posted().unwrap();
    let moved = carrier.len();
    assert!(engine.posted_is_empty());
    assert_eq!(moved, queued);
    assert_eq!(carrier.stamps.entries[0].shown, Some(shown));
    let newer = usize::from(queued < QUEUE_BOUND);
    if newer != 0 {
        assert_eq!(
            engine.post_at(press.clone(), (queued + 1) as f64),
            Verdict::Queued
        );
    }
    match seed {
        Some(TransferSeed::Reorder) => {
            carrier.events.rotate_left(1);
            carrier.stamps.entries.rotate_left(1);
        }
        Some(TransferSeed::DropLast) => {
            carrier.events.pop_back();
            carrier.stamps.entries.pop_back();
        }
        Some(TransferSeed::ScanTwice) => engine.seed_second_transfer_scan = true,
        Some(TransferSeed::Restamp) => {
            carrier.stamps.entries[0].arrival = Arrival::try_from((queued + 1) as f64).unwrap();
        }
        None => {}
    }
    assert!(engine.restore_posted(carrier).is_ok());
    if engine.transfer_visits > queued {
        return Err("return visits a carried record more than once");
    }
    assert_eq!(calls.get(), 0, "queue operations make no clock reads");
    while engine.run() == Verdict::Accepted {}

    let turns: Vec<_> = engine
        .turns(1)
        .into_iter()
        .filter(|turn| matches!(turn.cause, Cause::Event(_)))
        .collect();
    if turns.len() != queued + newer {
        return Err("the transfer lost a record");
    }
    if turns[0].cause
        != Cause::Event(Event::Shown {
            revision,
            generation,
            input: Box::new(press.clone()),
        })
        || turns[1..]
            .iter()
            .any(|turn| turn.cause != Cause::Event(press.clone()))
    {
        return Err("posted content or order changed");
    }
    if turns
        .iter()
        .map(|turn| turn.arrival.map(Arrival::ms))
        .ne((1..=queued + newer).map(|ms| Some(ms as f64)))
    {
        return Err("the transfer changed an arrival");
    }
    eprintln!(
        "queued={queued} moved={moved} return_visits={} turns={} clock_reads={} {:?}",
        engine.transfer_visits,
        turns.len(),
        calls.get(),
        start.elapsed()
    );
    Ok((turns, calls.get()))
}

#[test]
fn posted_transfer_keeps_arrival_and_a_read_leaves_the_turns_alone() {
    for queued in [2, 16] {
        assert_eq!(
            posted_trace(queued, true, None),
            posted_trace(queued, false, None)
        );
        assert!(posted_trace(queued, false, None).is_ok());
    }
}

#[test]
fn the_transfer_check_refuses_reordering_loss_and_restamping() {
    for (seed, reason) in [
        (TransferSeed::Reorder, "posted content or order changed"),
        (TransferSeed::DropLast, "the transfer lost a record"),
        (TransferSeed::Restamp, "the transfer changed an arrival"),
        (
            TransferSeed::ScanTwice,
            "return visits a carried record more than once",
        ),
    ] {
        assert_eq!(posted_trace(8, true, Some(seed)), Err(reason));
        eprintln!("refused transfer seed: {reason}");
    }
}

#[test]
fn a_refused_return_preserves_both_fifos_and_a_refused_post_preserves_time() {
    let (mut engine, _, _, node) = boot(7, 8);
    let press = Event::Press { node };
    assert_eq!(engine.post_at(press.clone(), 1.), Verdict::Queued);
    let carried = engine.take_posted().unwrap();
    for _ in 0..QUEUE_BOUND {
        assert_eq!(engine.post_at(press.clone(), 2.), Verdict::Queued);
    }
    assert_eq!(engine.post_at(press.clone(), 100.), Verdict::QueueFull);
    let Err((Verdict::QueueFull, carried)) = engine.restore_posted(carried) else {
        panic!("the queue has no room for the carrier's input");
    };
    assert_eq!(engine.posted_len(), QUEUE_BOUND);
    assert_eq!(carried.stamps.entries[0].arrival.ms(), 1.);
    drop(engine.take_posted().unwrap());
    assert_eq!(engine.post_at(press, 3.), Verdict::Queued);
    assert!(engine.restore_posted(carried).is_ok());
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.run(), Verdict::Idle);
    let turns = engine.turns(1);
    assert_eq!(
        turns
            .iter()
            .map(|turn| turn.arrival.map(Arrival::ms))
            .collect::<Vec<_>>(),
        [Some(1.), Some(3.)]
    );
}

fn legacy_shown_trace(seeded: bool) -> Result<(), Verdict> {
    let (mut engine, revision, generation, node) = boot(7, 0);
    let identity = engine.shown_identity();
    let press = Event::Press { node };
    assert_eq!(
        engine.post_shown_at(identity, revision, generation, press.clone(), 1.),
        Verdict::Queued
    );
    assert_eq!(engine.post_at(press, 2.), Verdict::Queued);
    assert_eq!(engine.posted_len(), 2);
    if seeded {
        engine.replies.as_mut().unwrap().posted_stamps.entries[0].shown = None;
    }
    let verdict = engine.run();
    if verdict != Verdict::Accepted {
        return Err(verdict);
    }
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.state(&["count".into()]).unwrap(), ["2"]);
    assert_eq!(
        engine
            .turns(1)
            .iter()
            .map(|t| t.arrival.map(Arrival::ms))
            .collect::<Vec<_>>(),
        [Some(1.), Some(2.)]
    );
    Ok(())
}

#[test]
fn typed_posted_read_keeps_arrivals_and_shown_identity() {
    assert_eq!(legacy_shown_trace(false), Ok(()));
    assert_eq!(legacy_shown_trace(true), Err(Verdict::WrongSession));
}

#[test]
fn legacy_posted_ordinary_read_keeps_arrivals() {
    let (mut engine, _, _, node) = boot(7, 0);
    for at in [1., 2.] {
        assert_eq!(engine.post_at(Event::Press { node }, at), Verdict::Queued);
    }
    assert_eq!(engine.posted().iter().count(), 2);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(
        engine
            .turns(1)
            .iter()
            .map(|t| t.arrival.map(Arrival::ms))
            .collect::<Vec<_>>(),
        [Some(1.), Some(2.)]
    );
}

#[test]
fn legacy_posted_length_change_restamps_awaiting_image_carriers() {
    let (mut engine, _, _, node) = boot(7, 0);
    let press = Event::Press { node };
    assert_eq!(engine.post_at(press.clone(), 1.), Verdict::Queued);
    assert_eq!(engine.post_at(press.clone(), 2.), Verdict::Queued);
    let mut carried = std::mem::take(&mut *engine.posted());
    carried.pop_front();
    *engine.posted() = carried;
    assert_eq!(engine.run(), Verdict::Accepted);
    engine.posted().push_back(press);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(
        engine
            .turns(1)
            .iter()
            .map(|t| t.arrival.map(Arrival::ms))
            .collect::<Vec<_>>(),
        [Some(2.), Some(2.)]
    );
}

fn return_before_wake(
    resident: usize,
    seeded: bool,
    sample: impl FnMut() -> f64 + 'static,
) -> (Verdict, String, Verdict, String) {
    let (mut engine, _, _, node) = boot(7, 0);
    assert_eq!(engine.live_clock(Box::new(sample)), Verdict::Accepted);
    assert_eq!(
        engine.post(Event::Clock {
            by_ms: Some(f64::from_bits(super::input::WAKE_TAG))
        }),
        Verdict::Queued
    );
    let carried = engine.take_posted().unwrap();
    let arm = engine.armed_deadline().unwrap();
    assert_eq!(engine.post_deadline(arm, 10.), Verdict::Queued);
    for _ in 1..resident {
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    }
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| engine.posted().len())).is_err()
    );
    let start = std::time::Instant::now();
    if seeded {
        engine.replies.as_mut().unwrap().queue_seed = Some(super::input::QueueSeed::ReuseRawTag);
    }
    assert!(engine.restore_posted(carried).is_ok());
    let visits = engine.replies.as_ref().unwrap().queue_visits;
    assert_eq!(engine.transfer_visits, 1);
    assert_eq!(visits, if seeded { 0 } else { resident + 1 });
    eprintln!(
        "resident={resident} return_visits=1 wake_visits={visits} {:?}",
        start.elapsed()
    );
    let first = engine.run();
    let after_first = engine.state(&["count".into()]).unwrap().remove(0);
    let second = engine.run();
    let after_second = engine.state(&["count".into()]).unwrap().remove(0);
    for _ in 1..resident {
        assert_eq!(engine.run(), Verdict::Accepted);
    }
    assert_eq!(
        engine.state(&["count".into()]).unwrap(),
        [resident.to_string()]
    );
    (first, after_first, second, after_second)
}

#[test]
fn returning_raw_clock_does_not_spend_a_newer_captured_wake() {
    for resident in [1, 8] {
        assert_eq!(
            return_before_wake(resident, false, || 10.),
            (
                Verdict::AppRefused,
                "0".into(),
                Verdict::Accepted,
                "1".into()
            )
        );
    }
    assert_eq!(
        return_before_wake(1, true, || 10.),
        (
            Verdict::Accepted,
            "1".into(),
            Verdict::AppRefused,
            "1".into()
        )
    );
    let start = std::time::Instant::now();
    assert_eq!(
        return_before_wake(1, false, move || 10.
            + start.elapsed().as_secs_f64() * 1_000.),
        (
            Verdict::AppRefused,
            "0".into(),
            Verdict::Accepted,
            "1".into()
        )
    );
}

fn legacy_drain_trace<S: Answering>(
    (mut engine, _, _, node): (Interim<S>, u64, u32, Node),
    queued: usize,
    seeded: bool,
) -> Result<(), &'static str>
where
    Interim<S>: Engine,
{
    // Use the compatibility deque to exercise lengths above the admission bound.
    engine
        .posted()
        .extend((0..queued).map(|_| Event::Press { node }));
    if queued >= QUEUE_BOUND {
        assert_eq!(engine.post(Event::Press { node }), Verdict::QueueFull);
    }
    engine.seed_legacy_rescan = seeded;
    let start = std::time::Instant::now();
    let mut runs = 0;
    while !engine.posted().is_empty() {
        assert_eq!(engine.run(), Verdict::Accepted);
        runs += 1;
    }
    assert_eq!(runs, queued);
    assert_eq!(
        engine.state(&["count".into()]).unwrap(),
        [queued.to_string()]
    );
    eprintln!(
        "{queued} queued: {} visits, clock={}, shown={}, seed={seeded}, {:?}",
        engine.legacy_visits,
        S::Clock::SELECTED,
        S::CAPTURES_SHOWN,
        start.elapsed()
    );
    let restamps = !S::Clock::SELECTED && engine.uses_posted_stamps();
    let visits = queued * (1 + usize::from(restamps));
    if engine.legacy_visits > visits {
        return Err("drain may restamp once and visits each dispatched record once");
    }
    assert!(engine.legacy_visits >= queued);
    Ok(())
}

#[test]
fn legacy_posted_drain_visits_each_event_once() {
    for queued in [8, 64, 512] {
        type ClockOnly = Interim<CapturedInputs<true, false>>;
        type ShownOnly = Interim<CapturedInputs<false, true>>;
        assert_eq!(legacy_drain_trace(boot(7, 0), queued, false), Ok(()));
        assert_eq!(
            legacy_drain_trace(boot_with(7, 0, Interim::new), queued, false),
            Ok(())
        );
        assert_eq!(
            legacy_drain_trace(boot_with(7, 0, ClockOnly::from_captured_app), queued, false),
            Ok(())
        );
        assert_eq!(
            legacy_drain_trace(boot_with(7, 0, ShownOnly::from_captured_app), queued, false),
            Ok(())
        );
    }
    assert_eq!(
        legacy_drain_trace(boot(7, 0), 8, true),
        Err("drain may restamp once and visits each dispatched record once")
    );
}

#[test]
fn replay_does_not_use_a_later_dispatch_time_as_the_arrival_floor() {
    let (mut live, _, _, node) = boot(7, 0);
    let (mut replay, ..) = boot(7, 0);
    let clock = Event::Clock { by_ms: Some(10.) };
    assert_eq!(live.post_at(clock, 1.), Verdict::Queued);
    assert_eq!(live.post_at(Event::Press { node }, 2.), Verdict::Queued);
    assert_eq!(live.run(), Verdict::Accepted);
    assert_eq!(live.run(), Verdict::Accepted);
    for turn in live.turns(1) {
        let Cause::Event(event) = turn.cause else {
            panic!("an ordinary journal event")
        };
        assert_eq!(replay.replay_event(event, turn.arrival), Verdict::Accepted);
    }
    assert_eq!(live.turns(1), replay.turns(1));
    let floor = |engine: &TestEngine| {
        engine
            .replies
            .as_ref()
            .unwrap()
            .clock
            .arm()
            .unwrap()
            .arrival
            .map(Arrival::ms)
    };
    assert_eq!(live.runner.as_ref().unwrap().now_ms(), 10.);
    assert_eq!(replay.runner.as_ref().unwrap().now_ms(), 10.);
    assert_eq!(floor(&live), Some(2.));
    assert_eq!(floor(&replay), floor(&live));
}

#[test]
fn replay_refuses_to_dispatch_an_already_queued_record() {
    let (mut engine, _, _, node) = boot(7, 0);
    assert_eq!(engine.post_at(Event::Press { node }, 3.), Verdict::Queued);
    let turns = engine.turns(0);
    assert_eq!(engine.replay_event(Event::Back, None), Verdict::OutOfOrder);
    assert_eq!(engine.posted_len(), 1);
    assert_eq!(engine.turns(0), turns);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.turns(1)[0].arrival.map(Arrival::ms), Some(3.));
}

#[test]
fn legacy_accessor_refuses_replacement_of_a_captured_press() {
    let (mut engine, revision, generation, node) = boot(7, 0);
    let Answered::Node(Some(other)) = engine
        .sync(Question::Find {
            test_id: "other".into(),
        })
        .unwrap()
    else {
        panic!("the second button is mounted");
    };
    let other_generation = engine.raw_field_generation(other).unwrap();
    let identity = engine.shown_identity();
    let press = Event::Press { node };
    assert_eq!(
        engine.post_shown_at(identity, revision, generation, press.clone(), 1.),
        Verdict::Queued
    );
    let borrow = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        engine.posted()[0] = Event::Shown {
            revision,
            generation: other_generation,
            input: Box::new(Event::Press { node: other }),
        };
    }));
    assert!(
        borrow.is_err(),
        "a captured shown input forbids the legacy borrow"
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(
        engine.turns(1)[0].cause,
        Cause::Event(Event::Shown {
            revision,
            generation,
            input: Box::new(press)
        })
    );
}

#[test]
fn dropped_input_leaves_the_same_arrival_floor_after_replay() {
    let (mut live, revision, generation, node) = boot(7, 0);
    let (mut reopened, _, _, _) = boot(7, 0);
    let identity = live.shown_identity();
    let press = Event::Press { node };
    assert_eq!(
        live.post_shown_at(identity, revision, generation + 1, press.clone(), 10.),
        Verdict::Queued
    );
    assert_eq!(live.run(), Verdict::Dropped);
    assert!(live.turns(1).is_empty());
    assert_eq!(live.post_at(press.clone(), 5.), reopened.post_at(press, 5.));
    assert_eq!(live.run(), reopened.run());
    assert_eq!(live.turns(1), reopened.turns(1));
}

#[test]
fn carried_raw_text_uses_the_same_generation_check_as_the_engine() {
    let (mut engine, revision, generation, node) = boot(7, 0);
    assert_eq!(
        engine.post(Event::Text {
            node,
            text: "draft".into()
        }),
        Verdict::Queued
    );
    let targets = [
        exact_scene::Target::new(revision, node, generation),
        exact_scene::Target::new(revision, node, generation + 1),
        exact_scene::Target::new(revision, node + 1, generation),
    ];
    let resident = targets.map(|target| engine.posted_field_edit(target));
    assert_eq!(resident, [true, false, false]);
    let carried = engine.take_posted().unwrap();
    assert_eq!(
        targets.map(|target| carried.posted_field_edit(target)),
        resident
    );
}

fn untouched_return<S: Answering>(
    (mut engine, _, _, node): (Interim<S>, u64, u32, Node),
    queued: usize,
    seeded: bool,
) -> Result<(), usize>
where
    Interim<S>: Engine,
{
    engine.seed_second_transfer_scan = seeded;
    if queued <= QUEUE_BOUND {
        for _ in 0..queued {
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        }
    } else {
        engine
            .posted()
            .extend((0..queued).map(|_| Event::Press { node }));
    }
    let carried = engine.take_posted().unwrap();
    let start = std::time::Instant::now();
    assert!(
        engine.restore_posted(carried).is_ok(),
        "return {queued} carried inputs to an empty FIFO"
    );
    eprintln!(
        "{queued} carried: {} visits, {:?}",
        engine.transfer_visits,
        start.elapsed()
    );
    assert_eq!(engine.posted_len(), queued);
    if engine.transfer_visits != 0 {
        return Err(engine.transfer_visits);
    }
    Ok(())
}

#[test]
fn returning_an_untouched_fifo_visits_no_carried_records() {
    type ClockOnly = Interim<CapturedInputs<true, false>>;
    type ShownOnly = Interim<CapturedInputs<false, true>>;
    for queued in [8, 64, 512] {
        assert_eq!(untouched_return(boot(7, 0), queued, false), Ok(()));
        assert_eq!(
            untouched_return(boot_with(7, 0, Interim::new), queued, false),
            Ok(())
        );
        assert_eq!(
            untouched_return(boot_with(7, 0, ClockOnly::from_captured_app), queued, false),
            Ok(())
        );
        assert_eq!(
            untouched_return(boot_with(7, 0, ShownOnly::from_captured_app), queued, false),
            Ok(())
        );
    }
    assert_eq!(untouched_return(boot(7, 0), 8, true), Err(16));
}
