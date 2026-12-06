use super::*;

#[derive(Clone, Copy)]
enum Competitor {
    Drain,
    Thermal,
    SkipsHelping,
}

fn contended_activity_post(
    depth: usize,
    optimistic_budget: usize,
    competitor: Competitor,
) -> Result<(), &'static str> {
    let (main, mut frame) = ShellCrossing::<()>::new().split();
    assert!(main.lifecycle(Lifecycle::Resume, 100, 10));
    assert!(main.lifecycle(Lifecycle::WindowFocus(true), 101, 11));
    assert_eq!(
        frame.drain().inputs,
        [Input::Focus {
            focused: true,
            at_ns: 11,
            wall_ns: 101,
        }]
    );
    let mut expected = VecDeque::new();
    for at_ns in 200..200 + depth as u64 {
        assert!(main.lifecycle(Lifecycle::TrimMemory(1), at_ns, 20));
        expected.push_back(StampedLifecycle {
            edge: Lifecycle::TrimMemory(1),
            at_ns,
            input_ns: 20,
        });
    }

    let shared = &main.0.shared;
    let before = shared.admission_attempts.load(Ordering::Relaxed);
    let started = Instant::now();
    let mut overflow = 0;
    let mut record = |edge, at_ns, input_ns, accepted| {
        if accepted {
            expected.push_back(StampedLifecycle {
                edge,
                at_ns,
                input_ns,
            });
        } else {
            overflow += 1;
        }
    };
    let (activity_accepted, prepared_and_fresh, batch) = thread::scope(|scope| {
        let (optimistic, competing) = channel();
        let (retry, proceed) = channel();
        let (slot, published) = channel();
        let (resume, suspended) = channel();
        let activity_main = &main;
        let activity = scope.spawn(move || {
            activity_main.lifecycle_with(
                Lifecycle::Pause,
                400,
                40,
                optimistic_budget,
                || {
                    optimistic.send(()).unwrap();
                    proceed.recv_timeout(TEST_WAIT).unwrap();
                },
                || {
                    slot.send(()).unwrap();
                    suspended.recv_timeout(TEST_WAIT).unwrap();
                },
            )
        });

        for offset in 0..optimistic_budget {
            competing.recv_timeout(TEST_WAIT).unwrap();
            let at = 300 + offset as u64;
            record(
                Lifecycle::Thermal(1),
                at,
                30,
                main.lifecycle(Lifecycle::Thermal(1), at, 30),
            );
            if offset + 1 != optimistic_budget {
                retry.send(()).unwrap();
            }
        }

        let (prepared, ready) = channel();
        let (exchange, held) = channel();
        let prepared = scope.spawn(move || {
            shared.update_with(
                || {},
                || {
                    prepared.send(()).unwrap();
                    held.recv_timeout(TEST_WAIT).unwrap();
                },
                |state| Continue(state.post_lifecycle(Lifecycle::Thermal(2), 350, 35).0),
            )
        });
        ready.recv_timeout(TEST_WAIT).unwrap();
        retry.send(()).unwrap();
        published.recv_timeout(TEST_WAIT).unwrap();
        exchange.send(()).unwrap();
        let prepared_accepted = prepared.join().unwrap();

        let (completed, drained) = channel();
        let fresh_main = &main;
        scope.spawn(move || {
            let thermal = match competitor {
                Competitor::Drain => None,
                Competitor::Thermal => Some(fresh_main.lifecycle(Lifecycle::Thermal(3), 450, 45)),
                Competitor::SkipsHelping => {
                    let current = shared.state.load();
                    let mut next = (**current).clone();
                    let (accepted, posted) = next.post_lifecycle(Lifecycle::Thermal(3), 450, 45);
                    assert!(posted);
                    assert!(shared.exchange(&current, next));
                    Some(accepted)
                }
            };
            let _ = completed.send((thermal, frame.drain()));
        });

        let batch = drained.recv_timeout(Duration::from_millis(500));
        resume.send(()).unwrap();
        let activity_accepted = activity.join().unwrap();
        (activity_accepted, prepared_accepted, batch)
    });

    let (fresh, batch) = batch.map_err(|_| "a competing writer waited for the Activity")?;
    let thermal_posts = optimistic_budget + usize::from(matches!(competitor, Competitor::Thermal));
    let work = shared.admission_attempts.load(Ordering::Relaxed) - before - thermal_posts;
    println!(
        "{depth} retained edges: {work} Activity attempts in {:?}",
        started.elapsed()
    );
    if work > ACTIVITY_ATTEMPT_BOUND {
        return Err("Activity exceeded the publication attempt bound");
    }
    assert_eq!(work, 4);
    record(Lifecycle::Thermal(2), 350, 35, prepared_and_fresh);
    record(Lifecycle::Pause, 400, 40, activity_accepted);
    if let Some(accepted) = fresh {
        record(Lifecycle::Thermal(3), 450, 45, accepted);
    }
    if batch.lifecycle != expected {
        return Err("a fresh writer overtook the pending Activity operation");
    }
    assert_eq!(batch.lifecycle_overflow, overflow);
    assert_eq!(
        batch.inputs,
        [Input::Focus {
            focused: false,
            at_ns: 40,
            wall_ns: 400,
        }]
    );
    Ok(())
}

#[test]
fn frame_drain_helps_a_suspended_activity_and_completes_without_it() {
    for depth in [4, LIFECYCLE_CAPACITY - 1] {
        contended_activity_post(depth, ACTIVITY_OPTIMISTIC_ATTEMPTS, Competitor::Drain).unwrap();
    }
}

#[test]
fn fresh_writer_helps_after_a_prepared_writer_overtakes_the_activity() {
    for depth in [4, LIFECYCLE_CAPACITY - 1] {
        contended_activity_post(depth, ACTIVITY_OPTIMISTIC_ATTEMPTS, Competitor::Thermal).unwrap();
    }
}

#[test]
fn seeded_fresh_writer_without_help_overtakes_activity() {
    assert_eq!(
        contended_activity_post(4, ACTIVITY_OPTIMISTIC_ATTEMPTS, Competitor::SkipsHelping),
        Err("a fresh writer overtook the pending Activity operation")
    );
}

#[test]
fn seeded_extra_activity_retries_exceed_the_publication_budget() {
    for depth in [4, LIFECYCLE_CAPACITY - 1] {
        assert_eq!(
            contended_activity_post(depth, 8, Competitor::Thermal),
            Err("Activity exceeded the publication attempt bound")
        );
    }
}

#[derive(Clone, Copy)]
enum Resumption {
    ParkedFrame { omit_wake: bool, hold_signal: bool },
    WritersInFlight,
    ActivityAlone,
}

fn pause_after_contention(schedule: Resumption) -> Result<(), &'static str> {
    let (main, mut frame) = ShellCrossing::<()>::new().split();
    assert!(main.lifecycle(Lifecycle::Resume, 100, 10));
    assert!(main.lifecycle(Lifecycle::WindowFocus(true), 101, 11));
    frame.drain();
    let shared = &main.0.shared;
    let activity_main = &main;
    let (lifecycle, inputs) = thread::scope(|scope| {
        let (optimistic, competing) = channel();
        let (retry, proceed) = channel();
        let (slot, published) = channel();
        let (resume, suspended) = channel();
        let (resuming, resumed) = channel();
        let activity = scope.spawn(move || {
            activity_main.lifecycle_with(
                Lifecycle::Pause,
                400,
                40,
                ACTIVITY_OPTIMISTIC_ATTEMPTS,
                || {
                    optimistic.send(()).unwrap();
                    proceed.recv_timeout(TEST_WAIT).unwrap();
                },
                || {
                    slot.send(()).unwrap();
                    suspended.recv_timeout(TEST_WAIT).unwrap();
                    resuming.send(()).unwrap();
                },
            )
        });
        for attempt in 0..ACTIVITY_OPTIMISTIC_ATTEMPTS {
            competing.recv_timeout(TEST_WAIT).unwrap();
            assert!(main.lifecycle(Lifecycle::Thermal(1), 300 + attempt as u64, 30));
            if attempt + 1 < ACTIVITY_OPTIMISTIC_ATTEMPTS {
                retry.send(()).unwrap();
            }
        }
        let competing_edges = frame.drain().lifecycle;
        assert_eq!(competing_edges.len(), ACTIVITY_OPTIMISTIC_ATTEMPTS);
        assert!(competing_edges
            .iter()
            .all(|edge| edge.edge == Lifecycle::Thermal(1)));

        let batch = match schedule {
            Resumption::ParkedFrame {
                omit_wake,
                hold_signal,
            } => {
                let (waiting, parked) = channel();
                let (wake, wait) = std::sync::mpsc::sync_channel(1);
                let (return_from_wake, held) = channel();
                let first_signal = std::sync::Mutex::new(hold_signal.then_some(held));
                let helper = scope.spawn(move || {
                    frame.register_wake(Arc::new(move || {
                        let held = first_signal.lock().unwrap().take();
                        if !omit_wake {
                            let _ = wake.try_send(());
                        }
                        if let Some(held) = held {
                            held.recv_timeout(TEST_WAIT).unwrap();
                        }
                    }));
                    assert!(frame.drain().lifecycle.is_empty());
                    assert!(wait.try_recv().is_err());
                    waiting.send(()).unwrap();
                    wait.recv_timeout(Duration::from_millis(500))
                        .ok()
                        .map(|()| frame.drain())
                });
                parked.recv_timeout(TEST_WAIT).unwrap();
                retry.send(()).unwrap();
                let batch = if hold_signal {
                    let batch = helper.join().unwrap();
                    assert!(shared.activity_offer.load().is_none());
                    return_from_wake.send(()).unwrap();
                    published.recv_timeout(TEST_WAIT).unwrap();
                    batch
                } else {
                    published.recv_timeout(TEST_WAIT).unwrap();
                    helper.join().unwrap()
                };
                resume.send(()).unwrap();
                assert!(activity.join().unwrap());
                batch.ok_or("publication did not wake the parked frame")?
            }
            Resumption::WritersInFlight => {
                let (ready, prepared) = channel();
                let (exchange, held) = channel();
                let writer = scope.spawn(move || {
                    let first = std::cell::Cell::new(true);
                    shared.update_with(
                        || {},
                        || {
                            if first.replace(false) {
                                ready.send(()).unwrap();
                                held.recv_timeout(TEST_WAIT).unwrap();
                            }
                        },
                        |state| Continue(state.post_lifecycle(Lifecycle::Thermal(2), 350, 35).0),
                    )
                });
                prepared.recv_timeout(TEST_WAIT).unwrap();
                retry.send(()).unwrap();
                published.recv_timeout(TEST_WAIT).unwrap();
                let (ready, fresh) = channel();
                let (exchange_fresh, held) = channel();
                let fresh_writer = scope.spawn(move || {
                    shared.update_after_snapshot(
                        || {
                            ready.send(()).unwrap();
                            held.recv_timeout(TEST_WAIT).unwrap();
                        },
                        |state| Continue(state.post_lifecycle(Lifecycle::Thermal(3), 450, 45).0),
                    )
                });
                fresh.recv_timeout(TEST_WAIT).unwrap();
                resume.send(()).unwrap();
                resumed.recv_timeout(TEST_WAIT).unwrap();
                exchange.send(()).unwrap();
                exchange_fresh.send(()).unwrap();
                assert!(activity.join().unwrap());
                assert!(writer.join().unwrap());
                assert!(fresh_writer.join().unwrap());
                frame.drain()
            }
            Resumption::ActivityAlone => {
                retry.send(()).unwrap();
                published.recv_timeout(TEST_WAIT).unwrap();
                let exchanges = main.snapshot_exchanges();
                resume.send(()).unwrap();
                assert!(activity.join().unwrap());
                assert_eq!(main.snapshot_exchanges() - exchanges, 1);
                frame.drain()
            }
        };
        assert_eq!(batch.lifecycle_overflow, 0);
        Ok((batch.lifecycle, batch.inputs))
    })?;
    assert_eq!(
        inputs,
        [Input::Focus {
            focused: false,
            at_ns: 40,
            wall_ns: 400,
        }]
    );
    let pause = StampedLifecycle {
        edge: Lifecycle::Pause,
        at_ns: 400,
        input_ns: 40,
    };
    if matches!(schedule, Resumption::WritersInFlight) {
        let prepared = StampedLifecycle {
            edge: Lifecycle::Thermal(2),
            at_ns: 350,
            input_ns: 35,
        };
        let fresh = StampedLifecycle {
            edge: Lifecycle::Thermal(3),
            at_ns: 450,
            input_ns: 45,
        };
        assert!(
            lifecycle == [prepared, pause, fresh]
                || lifecycle == [pause, prepared, fresh]
                || lifecycle == [pause, fresh, prepared],
            "{lifecycle:?}"
        );
    } else {
        assert_eq!(lifecycle, [pause]);
    }
    Ok(())
}

#[test]
fn a_parked_frame_wakes_and_finishes_a_newly_pending_pause() {
    pause_after_contention(Resumption::ParkedFrame {
        omit_wake: false,
        hold_signal: false,
    })
    .unwrap();
}

#[test]
fn seeded_omitting_the_pending_wake_leaves_the_frame_parked() {
    assert_eq!(
        pause_after_contention(Resumption::ParkedFrame {
            omit_wake: true,
            hold_signal: false
        }),
        Err("publication did not wake the parked frame")
    );
}

#[test]
fn a_frame_consuming_the_wake_before_the_publisher_returns_can_finish_the_pause() {
    pause_after_contention(Resumption::ParkedFrame {
        omit_wake: false,
        hold_signal: true,
    })
    .unwrap();
}

#[test]
fn activity_resumes_with_prepared_and_fresh_writers_in_flight() {
    pause_after_contention(Resumption::WritersInFlight).unwrap();
}

#[test]
fn activity_finishes_its_pending_pause_after_competitors_stop() {
    pause_after_contention(Resumption::ActivityAlone).unwrap();
}

fn simultaneous_helpers(depth: usize, optimistic: usize) -> Result<(), usize> {
    let (main, mut frame) = ShellCrossing::<()>::new().split();
    for stamp in 0..depth {
        assert!(main.lifecycle(Lifecycle::TrimMemory(1), stamp as u64, 0));
    }
    let started = Instant::now();
    let shared = &main.0.shared;
    let (reached, arrivals) = channel();
    let (release_old, old) = channel();
    let (release_new, new) = channel();
    let (old, new) = (std::sync::Mutex::new(old), std::sync::Mutex::new(new));
    assert!(shared
        .before_helper_exchange
        .set(Box::new(move |state| {
            let prepared = state.inbox.thermal_revision > optimistic as u64;
            reached.send((prepared, thread::current().id())).unwrap();
            let gate = if prepared { &new } else { &old };
            gate.lock().unwrap().recv_timeout(TEST_WAIT).unwrap();
        }))
        .is_ok());

    thread::scope(|scope| {
        let (optimistic_ready, retries) = channel();
        let (retry, proceed) = channel();
        let (stored, offered) = channel();
        let activity = scope.spawn(|| {
            main.lifecycle_with(
                Lifecycle::Pause,
                400,
                40,
                optimistic,
                move || {
                    optimistic_ready.send(()).unwrap();
                    proceed.recv_timeout(TEST_WAIT).unwrap();
                },
                move || stored.send(()).unwrap(),
            )
        });
        for i in 0..optimistic {
            retries.recv_timeout(TEST_WAIT).unwrap();
            assert!(main.lifecycle(Lifecycle::Thermal(1), 300 + i as u64, 30));
            if i + 1 != optimistic {
                retry.send(()).unwrap();
            }
        }

        let (checked_slot, parked) = channel();
        let (overwrite, held) = channel();
        let (after_help, own_exchange) = channel();
        let thermal = scope.spawn(|| {
            let _writer = main.0.background.lock().unwrap();
            shared.update_with(
                || {},
                move || {
                    checked_slot.send(()).unwrap();
                    held.recv_timeout(TEST_WAIT).unwrap();
                },
                |state| {
                    let result = state.post_lifecycle(Lifecycle::Thermal(2), 350, 35);
                    assert!(result.0 && result.1);
                    state.inbox.thermal_revision += 1;
                    Continue(())
                },
            );
            shared.update_with(
                || {},
                {
                    let first = std::cell::Cell::new(true);
                    move || {
                        if first.replace(false) {
                            own_exchange.recv_timeout(TEST_WAIT).unwrap();
                        }
                    }
                },
                |state| Continue(state.post_lifecycle(Lifecycle::Thermal(3), 450, 45).0),
            )
        });
        parked.recv_timeout(TEST_WAIT).unwrap();
        retry.send(()).unwrap();
        offered.recv_timeout(TEST_WAIT).unwrap();
        let (drained, batch) = channel();
        let (finished, keep_alive) = channel();
        let frame = scope.spawn(move || {
            drained.send(frame.drain()).unwrap();
            keep_alive.recv_timeout(TEST_WAIT).unwrap();
        });

        let mut old_helpers = Vec::new();
        for _ in 0..2 {
            let (prepared, id) = arrivals.recv_timeout(TEST_WAIT).unwrap();
            assert!(!prepared);
            old_helpers.push(id);
        }
        assert_ne!(old_helpers[0], old_helpers[1]);
        overwrite.send(()).unwrap();
        let first = arrivals.recv_timeout(TEST_WAIT).unwrap();
        assert_eq!(first, (true, thermal.thread().id()));
        for _ in 0..2 {
            release_old.send(()).unwrap();
        }
        let mut new_helpers = vec![first.1];
        for _ in 0..2 {
            let (prepared, id) = arrivals.recv_timeout(TEST_WAIT).unwrap();
            assert!(prepared && !new_helpers.contains(&id));
            new_helpers.push(id);
        }
        for _ in 0..3 {
            release_new.send(()).unwrap();
        }
        assert!(activity.join().unwrap());
        let batch = batch.recv_timeout(TEST_WAIT).unwrap();
        after_help.send(()).unwrap();
        assert!(thermal.join().unwrap());
        finished.send(()).unwrap();
        frame.join().unwrap();

        let edges: Vec<_> = batch.lifecycle.iter().map(|record| record.edge).collect();
        assert_eq!(edges.len(), depth + optimistic + 2);
        assert_eq!(
            &edges[depth + optimistic..],
            [Lifecycle::Thermal(2), Lifecycle::Pause]
        );
    });

    let attempts = shared.admission_attempts.load(Ordering::Relaxed) - depth - optimistic;
    println!(
        "{depth} retained edges: {attempts} Activity attempts with simultaneous helpers in {:?}",
        started.elapsed()
    );
    if attempts > ACTIVITY_ATTEMPT_BOUND {
        return Err(attempts);
    }
    assert_eq!(attempts, ACTIVITY_ATTEMPT_BOUND);
    Ok(())
}

#[test]
fn simultaneous_helpers_stay_within_the_activity_attempt_bound() {
    for depth in [1, 8] {
        simultaneous_helpers(depth, ACTIVITY_OPTIMISTIC_ATTEMPTS).unwrap();
    }
}

#[test]
fn seeded_extra_optimistic_attempt_exceeds_the_bound_with_simultaneous_helpers() {
    for depth in [1, 8] {
        assert_eq!(
            simultaneous_helpers(depth, ACTIVITY_OPTIMISTIC_ATTEMPTS + 1),
            Err(ACTIVITY_ATTEMPT_BOUND + 1)
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn the_frame_awaiting_thermal_startup_helps_a_terminal_offer() {
    let (main, frame) = ShellCrossing::<()>::new().split();
    thread::scope(|scope| {
        let (ready, parked) = channel();
        let (wake, wait) = std::sync::mpsc::sync_channel(1);
        let frame = scope.spawn(move || {
            frame.register_wake(Arc::new(move || {
                let _ = wake.try_send(());
            }));
            assert!(!frame.cancel_startup_or_release_ended());
            ready.send(()).unwrap();
            wait.recv_timeout(TEST_WAIT).unwrap();
            frame.cancel_startup_or_release_ended()
        });
        parked.recv_timeout(TEST_WAIT).unwrap();
        let (stored, offered) = channel();
        let (resume, suspended) = channel();
        let activity = scope.spawn(move || {
            main.lifecycle_with(
                Lifecycle::Destroy,
                100,
                10,
                0,
                || unreachable!(),
                || {
                    stored.send(()).unwrap();
                    suspended.recv_timeout(TEST_WAIT).unwrap();
                },
            )
        });
        offered.recv_timeout(TEST_WAIT).unwrap();
        let canceled = frame.join().unwrap();
        resume.send(()).unwrap();
        assert!(activity.join().unwrap());
        assert!(
            canceled,
            "the frame consumed the wake without helping Destroy"
        );
    });
}
