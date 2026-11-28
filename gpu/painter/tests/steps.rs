//! The painter driven one call a turn on a browser-shaped device; the same
//! case runs as WebAssembly in the browser check (`examples/web_steps.rs`).
#[path = "support/steps.rs"]
mod steps;
use exact_gpu_device::*;
use exact_gpu_painter::*;
use steps::*;

#[test]
fn the_painter_steps_once_a_turn_on_a_browser_device() {
    let (small, large) = (law(64), law(1024));
    eprintln!("rows 64: {small:?}\nrows 1024: {large:?}");
    assert!(
        large.submissions > small.submissions,
        "the larger list takes more submissions: {small:?} {large:?}"
    );
}

/// The seed: the blocking replay, which waits inside the turn, is refused by
/// the same device at its second poll.
#[test]
#[should_panic(expected = "polled twice within one turn")]
fn seeded_a_replay_that_waits_inside_a_turn_is_refused() {
    let mut d = ready(64);
    let mut painter = Painter::new(ShaderKey([0; 32]), 16, SubmissionId(10));
    let (texture, view) = (Handle::new(1, 1), Handle::new(1, 1));
    let _ = painter.replay(&mut d, texture, view, 2048, 64, &stripes(64));
}

/// The seed of the per-call law: a call that submits twice in one turn.
#[test]
#[should_panic(expected = "Submitted made 2 submissions")]
fn seeded_two_submissions_in_one_step_are_refused() {
    let mut d = ready(64);
    let mut painter = Painter::new(ShaderKey([0; 32]), 16, SubmissionId(10));
    let list = stripes(64);
    let mut replay = Replay::new(Handle::new(1, 1), Handle::new(1, 1), 2048, 64, &list);
    let _ = call(&mut d, |d| {
        let progress = painter.step(d, &mut replay).unwrap();
        d.submit(
            SubmissionId(99),
            &Frame {
                bytes: vec![],
                commands: vec![],
            },
        );
        progress
    });
}
