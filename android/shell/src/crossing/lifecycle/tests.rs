use super::*;
use crate::{Input, KeySample, Phase, ShellCrossing};
use std::collections::VecDeque;

fn refused_loss_after_gain(preserve_loss: bool, lost_wall_stamp: bool) -> Result<(), &'static str> {
    for (loss, gain) in [
        (Lifecycle::Pause, Lifecycle::Resume),
        (Lifecycle::WindowFocus(false), Lifecycle::WindowFocus(true)),
    ] {
        let (main, mut frame) = ShellCrossing::<()>::new().split();
        assert!(main.lifecycle(Lifecycle::Resume, 1, 1));
        assert!(main.lifecycle(Lifecycle::WindowFocus(true), 2, 2));
        frame.drain();
        for at in 3..66 {
            assert!(main.lifecycle(Lifecycle::TrimMemory(1), at, at));
        }
        let wall_ns = if lost_wall_stamp { 66 } else { 6600 };
        assert!(!main.lifecycle(loss, wall_ns, 66));
        let first = frame.drain();
        assert_eq!(first.lifecycle_overflow, 1);
        assert_eq!(
            first.lifecycle,
            (3..66)
                .map(|at_ns| StampedLifecycle {
                    edge: Lifecycle::TrimMemory(1),
                    at_ns,
                    input_ns: at_ns,
                })
                .collect::<VecDeque<_>>()
        );
        if first.inputs
            != [Input::Focus {
                focused: false,
                at_ns: 66,
                wall_ns: 6600,
            }]
        {
            return Err("the refused focus loss did not carry its original clock stamps");
        }
        assert!(main.lifecycle(gain, 67, 67));
        if preserve_loss {
            main.0.shared.update(|state| {
                state.inbox.refused_losses |= match loss {
                    Lifecycle::Pause => 1,
                    Lifecycle::WindowFocus(false) => 2,
                    _ => unreachable!(),
                };
            });
        }
        for at in 68..130 {
            assert!(main.lifecycle(Lifecycle::TrimMemory(1), at, at));
        }
        assert!(!main.lifecycle(loss, 13000, 130));
        let batch = frame.drain();
        let second_loss = Input::Focus {
            focused: false,
            at_ns: 130,
            wall_ns: 13000,
        };
        if !batch.inputs.contains(&second_loss) {
            return Err("the second refused loss did not reach the frame");
        }
        assert!(!main.input(Input::Key(KeySample {
            device: 1,
            code: 4,
            scan_code: 4,
            phase: Phase::Down,
            at_ns: 131,
            repeat_count: 0,
        })));
        assert_eq!(batch.lifecycle_overflow, 1);
        assert_eq!(
            batch.lifecycle,
            std::iter::once(StampedLifecycle {
                edge: gain,
                at_ns: 67,
                input_ns: 67,
            })
            .chain((68..130).map(|at_ns| StampedLifecycle {
                edge: Lifecycle::TrimMemory(1),
                at_ns,
                input_ns: at_ns,
            }))
            .collect::<VecDeque<_>>()
        );
        assert_eq!(
            batch.inputs,
            [
                Input::Focus {
                    focused: true,
                    at_ns: 67,
                    wall_ns: 67,
                },
                Input::Focus {
                    focused: false,
                    at_ns: 130,
                    wall_ns: 13000,
                },
            ]
        );
        let empty = frame.drain();
        assert!(empty.inputs.is_empty() && empty.lifecycle.is_empty());
        assert_eq!(empty.lifecycle_overflow, 0);
    }
    Ok(())
}

#[test]
fn a_refused_loss_after_an_accepted_gain_revokes_input_again() {
    refused_loss_after_gain(false, false).unwrap();
}

#[test]
fn seeded_loss_suppression_surviving_a_gain_leaves_input_enabled() {
    assert_eq!(
        refused_loss_after_gain(true, false),
        Err("the second refused loss did not reach the frame")
    );
}

#[test]
fn seeded_monotonic_time_used_for_a_refused_save_is_rejected() {
    assert_eq!(
        refused_loss_after_gain(false, true),
        Err("the refused focus loss did not carry its original clock stamps")
    );
}
