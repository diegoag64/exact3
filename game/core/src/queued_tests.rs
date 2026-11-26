use super::*;
use std::panic::{catch_unwind, AssertUnwindSafe};
struct Empty;
impl Game for Empty {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &u32) {}
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}
fn check(mode: u8, seed: bool) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let mut s = Sim::new::<Empty>(0, 0, Identity::default()).unwrap();
        #[cfg(debug_assertions)]
        {
            s.trace_fault = if seed { mode } else { 0 };
        }
        #[cfg(not(debug_assertions))]
        assert!(!seed);
        let press = |t| InputEvent {
            at: Tick(t),
            player: Player(0),
            kind: InputKind::Pressed("jump".into()),
        };
        if mode == 1 {
            s.input(press(0)).unwrap();
            s.step(1);
            assert!(s.inputs_queued(0).unwrap().is_empty());
            return;
        }
        let recording = s.record_inputs();
        s.hold_confirmation();
        let empty = s.checkpoint();
        s.input(press(0)).unwrap();
        let pressed = s.checkpoint();
        if mode == 6 {
            drop(recording);
            let _next = s.record_inputs();
            s.step(1);
            s.set_args(2u32);
            let state = |s: &Sim| {
                (
                    s.tick(),
                    s.hash(),
                    s.save(),
                    s.world().revision(),
                    s.input_cursor(),
                )
            };
            let before = state(&s);
            assert!(matches!(
                s.restore(&pressed),
                Err(Refused::RestoreOtherRecording)
            ));
            assert_eq!(state(&s), before);
            return;
        }
        if mode == 5 {
            assert!(Rc::ptr_eq(&s.trace.borrow().log, &pressed.state.queued_log));
        }
        let stale = s.input_cursor();
        s.restore(&empty).unwrap();
        assert!(s.inputs_queued(stale).unwrap_err().contains("beginning"));
        s.input(InputEvent {
            kind: InputKind::Released("jump".into()),
            ..press(0)
        })
        .unwrap();
        s.restore(&pressed).unwrap();
        assert_eq!(s.inputs_queued(0).unwrap(), [(Tick(0), press(0))]);
        s.step(1);
        s.confirm(Tick(0)).unwrap();
        s.release_inputs(Tick(0));
        assert!(s.inputs_queued(0).unwrap().is_empty());
        drop(recording);
        s.input(press(1)).unwrap();
        s.step(1);
        assert!(s.inputs_queued(0).unwrap().is_empty());
    }))
    .is_ok()
}
#[test]
fn queued_logs_preserve_their_recording_and_restore_cursor() {
    for mode in 1..=6 {
        assert!(check(mode, false), "trace mode {mode} failed");
    }
}
#[cfg(debug_assertions)]
#[test]
fn queued_log_seeds_follow_the_same_acceptance_path() {
    for mode in 1..=6 {
        assert!(!check(mode, true), "trace seed {mode} escaped");
    }
}
