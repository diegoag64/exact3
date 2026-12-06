use super::*;
use crate::KEY_TABLE;
use exact_android_shell::{KeySample, PointerSample};
use std::time::Instant;

fn key(device: i32, code: i32, phase: Phase, at_ns: u64) -> ShellInput {
    ShellInput::Key(KeySample {
        device,
        code,
        scan_code: 30,
        phase,
        at_ns,
        repeat_count: 0,
    })
}

fn pointer(phase: Phase, at_ns: u64, primary: bool) -> ShellInput {
    ShellInput::Pointer(PointerSample {
        id: 3,
        phase,
        at_ns,
        x_px: at_ns as f32,
        y_px: 4.0,
        density: 1.0,
        primary,
    })
}

/// Cost law of one adapter input: it reads at most one pending event (the
/// tail a move may replace), one held-key entry and that key's contacts (the
/// keyboards holding it), whatever the pending events `P` and held keys `K`.
/// With `n` keys held by keyboard 1 and their `n` downs pending, `apply`
/// takes six inputs; the result is the records each read.
fn visits_per_input(n: usize, apply: impl Fn(&mut AndroidInputAdapter, ShellInput)) -> Vec<usize> {
    let mut adapter = AndroidInputAdapter::new(1.0);
    adapter.set_resumed(true, HostTime(1), WallTime(1));
    adapter.set_window_focused(true, HostTime(2), WallTime(2));
    let codes: Vec<i32> = KEY_TABLE
        .iter()
        .map(|&(code, _)| code)
        .take(n + 1)
        .collect();
    for (at, &code) in codes[..n].iter().enumerate() {
        apply(&mut adapter, key(1, code, Phase::Down, 10 + at as u64));
    }
    apply(&mut adapter, pointer(Phase::Down, 100, true));
    assert_eq!(adapter.pending.len(), n + 1);
    let started = Instant::now();
    let inputs = [
        pointer(Phase::Move, 110, false),
        key(2, codes[0], Phase::Down, 120),
        key(1, codes[0], Phase::Up, 130),
        key(2, codes[0], Phase::Up, 140),
        key(1, codes[n], Phase::Down, 150),
        pointer(Phase::Up, 160, false),
    ];
    let visits = inputs
        .into_iter()
        .map(|input| {
            let before = adapter.visits;
            apply(&mut adapter, input);
            adapter.visits - before
        })
        .collect();
    println!(
        "{n} held and pending: {visits:?} records read in {:?}",
        started.elapsed()
    );
    assert_eq!(adapter.pending.len(), n + 5);
    visits
}

const BOUND: [usize; 6] = [1, 2, 3, 2, 1, 0];

fn law(n: usize, apply: impl Fn(&mut AndroidInputAdapter, ShellInput)) -> Result<(), Vec<usize>> {
    let visits = visits_per_input(n, apply);
    (visits == BOUND).then_some(()).ok_or(visits)
}

#[test]
fn an_adapter_input_reads_a_bounded_record_count_at_sizes_eightfold_apart() {
    for n in [3, 24] {
        law(n, AndroidInputAdapter::on_shell_input).unwrap();
    }
}

#[test]
fn seeded_scanning_every_held_key_per_input_is_refused() {
    fn scan_pending_tail(pending: &[AndroidEvent], visits: &mut usize) -> bool {
        let mut last_is_move = false;
        for event in pending {
            *visits += 1;
            last_is_move = matches!(
                event,
                AndroidEvent::Pointer {
                    phase: PointerPhase::Move,
                    ..
                }
            );
        }
        last_is_move
    }
    fn scan_held_keys<'a>(
        held_keys: &'a mut HashMap<i32, Vec<KeyContact>>,
        keycode: i32,
        visits: &mut usize,
    ) -> Option<&'a mut Vec<KeyContact>> {
        let mut matched = None;
        for (&code, contacts) in held_keys.iter_mut() {
            *visits += 1;
            if code == keycode {
                matched = Some(contacts);
            } else {
                *visits += contacts.len();
            }
        }
        matched
    }
    let scanning = |adapter: &mut AndroidInputAdapter, input| {
        adapter.on_shell_input_with(input, scan_pending_tail, scan_held_keys);
    };
    assert_eq!(law(3, scanning), Err(vec![4, 6, 7, 6, 4, 0]));
    assert_eq!(law(24, scanning), Err(vec![25, 48, 49, 48, 46, 0]));
}

/// The platform's focus returns, then a key goes down. `restored` makes the
/// adapter's world one restored from a save made while unfocused.
fn focus_then_key(restored: bool) -> Vec<AndroidEvent> {
    let mut adapter = AndroidInputAdapter::new(1.0);
    if restored {
        adapter.forget_world_focus();
    }
    let focus = ShellInput::Focus {
        focused: true,
        at_ns: 5,
        wall_ns: 1_005,
    };
    adapter.on_shell_input(focus);
    let (code, _) = KEY_TABLE[0];
    adapter.on_shell_input(key(1, code, Phase::Down, 10));
    adapter.drain()
}

#[test]
fn a_restored_world_is_given_the_first_focus_the_platform_reports() {
    let drained = focus_then_key(true);
    assert_eq!(
        drained.first(),
        Some(&AndroidEvent::Focus {
            at: HostTime(5),
            wall: WallTime(1_005),
            focused: true,
        })
    );
    assert_eq!(drained.len(), 2, "{drained:?}");
}

#[test]
fn seeded_a_restored_world_assumed_focused_never_hears_focus_return() {
    let drained = focus_then_key(false);
    assert!(
        !drained
            .iter()
            .any(|event| matches!(event, AndroidEvent::Focus { .. })),
        "{drained:?}"
    );
}
