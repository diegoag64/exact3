use super::*;
use crate::{Phase, PointerSample};

fn full_stream() -> (MainHandle<()>, FrameHandle<()>, Vec<Input>) {
    let (main, mut frame) = ShellCrossing::new().split();
    assert!(main.lifecycle(Lifecycle::Resume, 1, 1));
    assert!(main.lifecycle(Lifecycle::WindowFocus(true), 2, 2));
    assert_eq!(
        frame.drain().inputs,
        [Input::Focus {
            focused: true,
            at_ns: 2,
            wall_ns: 2,
        }]
    );
    let mut expected = Vec::new();
    for pair in 0..32 {
        for (at_ns, phase) in [(2 * pair + 3, Phase::Down), (2 * pair + 4, Phase::Up)] {
            let record = Input::Pointer(PointerSample {
                id: 0,
                phase,
                at_ns,
                x_px: at_ns as f32,
                y_px: 5.0,
                density: 1.0,
                primary: false,
            });
            assert!(main.input(record));
            expected.push(record);
        }
    }
    assert_eq!(expected.len(), INPUT_CAPACITY);
    (main, frame, expected)
}

fn save_suffix_case(before_drain: impl FnOnce(&mut State<()>)) -> Result<(), &'static str> {
    let (main, mut frame, expected) = full_stream();
    assert!(main.lifecycle(Lifecycle::Start, 67, 67));
    assert!(main.lifecycle(Lifecycle::Pause, 680, 68));
    assert!(main.lifecycle(Lifecycle::Stop, 690, 690));
    assert!(main.lifecycle(Lifecycle::TrimMemory(1), 700, 700));
    frame.0.edit(|state| {
        frame.0.apply_lifecycle(state);
        before_drain(state);
    });

    let full = frame.drain();
    assert_eq!(full.inputs, expected);
    if full.lifecycle
        != [StampedLifecycle {
            edge: Lifecycle::Start,
            at_ns: 67,
            input_ns: 67,
        }]
    {
        return Err("save suffix preceded focus loss");
    }
    let loss = frame.drain();
    assert_eq!(
        loss.inputs,
        [Input::Focus {
            focused: false,
            at_ns: 68,
            wall_ns: 680,
        }]
    );
    assert_eq!(
        loss.lifecycle,
        [
            StampedLifecycle {
                edge: Lifecycle::Pause,
                at_ns: 680,
                input_ns: 68,
            },
            StampedLifecycle {
                edge: Lifecycle::Stop,
                at_ns: 690,
                input_ns: 690,
            },
            StampedLifecycle {
                edge: Lifecycle::TrimMemory(1),
                at_ns: 700,
                input_ns: 700,
            },
        ]
    );
    assert_eq!(full.lifecycle_overflow + loss.lifecycle_overflow, 0);
    let empty = frame.drain();
    assert!(empty.inputs.is_empty() && empty.lifecycle.is_empty());
    Ok(())
}

#[test]
fn full_input_batch_holds_the_save_suffix_until_its_focus_loss() {
    save_suffix_case(|_| {}).unwrap();
}

#[test]
fn seeded_save_suffix_released_before_focus_loss() {
    let reason = save_suffix_case(|state| assert!(state.save_suffix.take().is_some())).unwrap_err();
    println!("{reason}");
    assert_eq!(reason, "save suffix preceded focus loss");
}

fn terminal_case(before_drain: impl FnOnce(&mut State<()>)) -> Result<(), &'static str> {
    let (main, mut frame, expected) = full_stream();
    let trims = (0..63)
        .map(|index| StampedLifecycle {
            edge: Lifecycle::TrimMemory(index),
            at_ns: 100 + index as u64,
            input_ns: 100 + index as u64,
        })
        .collect::<Vec<_>>();
    for trim in &trims {
        assert!(main.lifecycle(trim.edge, trim.at_ns, trim.at_ns));
    }
    assert!(!main.lifecycle(Lifecycle::Pause, 800, 80));
    assert!(main.lifecycle(Lifecycle::Destroy, 900, 90));
    frame.0.edit(|state| {
        frame.0.apply_lifecycle(state);
        before_drain(state);
    });

    let full = frame.drain();
    assert_eq!(full.inputs, expected);
    assert_eq!(full.lifecycle, trims);
    if full.lifecycle_overflow != 0 {
        return Err("terminal overflow preceded focus loss");
    }
    let terminal = frame.drain();
    assert_eq!(
        terminal.inputs,
        [Input::Focus {
            focused: false,
            at_ns: 80,
            wall_ns: 800,
        }]
    );
    assert_eq!(
        terminal.lifecycle,
        [StampedLifecycle {
            edge: Lifecycle::Destroy,
            at_ns: 900,
            input_ns: 90,
        }]
    );
    assert_eq!(terminal.lifecycle_overflow, 1);
    let empty = frame.drain();
    assert!(empty.inputs.is_empty() && empty.lifecycle.is_empty());
    assert_eq!(empty.lifecycle_overflow, 0);
    Ok(())
}

#[test]
fn full_lifecycle_fifo_holds_overflow_and_destroy_until_focus_loss() {
    terminal_case(|_| {}).unwrap();
}

#[test]
fn seeded_terminal_overflow_released_before_focus_loss() {
    let reason = terminal_case(|state| {
        assert!(std::mem::take(&mut state.loss_waits));
    })
    .unwrap_err();
    println!("{reason}");
    assert_eq!(reason, "terminal overflow preceded focus loss");
}

fn wait_bound(crossing: impl FnOnce(Duration) -> ShellCrossing<Owner>) -> Result<(), &'static str> {
    const BOUND: Duration = Duration::from_secs(1);
    let (main, mut frame) = crossing(Duration::from_secs(3)).split();
    let (send, drops) = channel();
    let id = main.open_window(Owner(1, send), facts(), 100, 100).unwrap();
    let window = frame.drain().window.unwrap();
    let (wake, signalled) = channel();
    frame.register_wake(Arc::new(move || wake.send(()).unwrap()));

    thread::scope(|scope| {
        let worker = scope.spawn(move || {
            signalled.recv_timeout(TEST_WAIT).unwrap();
            thread::sleep(Duration::from_secs(2));
            assert!(window.end_requested());
            drop(window);
        });
        let started = Instant::now();
        let outcome = main.surface_destroyed(&id, 200);
        let elapsed = started.elapsed();
        let window_released = drops.try_recv();
        worker.join().unwrap();
        println!("oversized bound returned {outcome:?} in {elapsed:?}");
        if !(BOUND..BOUND + Duration::from_millis(250)).contains(&elapsed) {
            return Err("holder did not return within the one-second wait bound");
        }
        assert_eq!(outcome, WaitOutcome::TimedOut);
        assert!(window_released.is_err());
        assert_eq!(main.window_timeouts(), 1);
        assert_eq!(drops.try_recv().unwrap(), 1);
        assert_eq!(main.surface_destroyed(&id, 300), WaitOutcome::Completed);
        Ok(())
    })
}

#[test]
fn an_oversized_wait_bound_times_out_before_delayed_release() {
    wait_bound(ShellCrossing::with_bound).unwrap();
}

#[test]
fn seeded_uncapped_wait_exceeds_one_second() {
    let reason = wait_bound(|bound| {
        let mut crossing = ShellCrossing::with_bound(bound);
        Arc::get_mut(&mut crossing.0).unwrap().bound = Duration::from_millis(1500);
        crossing
    })
    .unwrap_err();
    println!("{reason}");
    assert_eq!(
        reason,
        "holder did not return within the one-second wait bound"
    );
}
