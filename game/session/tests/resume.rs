//! What is held survives a load and a rewind whole: a dragged contact, a pad's
//! buttons and axes, pads that left and pads of two players. Each case runs the
//! same device events once without stopping and once through a save, a load and
//! a resume (or a rewind), and the inputs admitted from the resume on must be the
//! same, event for event, with the same hash and the same controls held. Each
//! `seeded_` test is a mutation the check beside it must refuse.
mod script;

use exact_game_core::{data, Identity, InputEvent, Player, PointerPhase};
use exact_game_drift::{Args, Drift, SEED};
use exact_game_session::{Bindings, DeviceEvent as D, GamepadAxis, GamepadButton, Held, Origin};
use exact_game_session::{Pad, Seed, Session};
use script::{Step, POINTS, SCALE, VIEW};

type Check = Result<(), String>;
type Steps = [(u64, Step)];

/// How the run that stops goes on: a load of its save into another session, or
/// a rewind to a checkpoint taken where the run that never stopped goes on.
#[derive(Clone, Copy, Debug)]
enum Stop {
    Load,
    Rewind,
}

fn session(seed: Option<Seed>, bindings: &Bindings) -> Result<Session, String> {
    let mut session = Session::new(1, 0);
    session.seed = seed;
    let args = data::encode(&Args::default());
    session.make(|| Ok(Origin::of::<Drift>(Identity::default(), args, SEED, |_| {})))?;
    session.attach(VIEW, POINTS, SCALE)?;
    session.devices(bindings.clone())?;
    Ok(session)
}

/// Gives `session` each step at its tick, running each tick through `end`.
fn drive(session: &mut Session, steps: &Steps, end: u64) -> Check {
    let mut steps = steps.iter().peekable();
    let now = |s: &Session| s.next_tick().map_or(0, |t| t.0);
    while now(session) < end {
        let tick = now(session);
        while let Some((_, step)) = steps.next_if(|(at, _)| *at == tick) {
            match step.clone() {
                Step::Device(event) => session.device(event)?,
                Step::Rebind(bindings) => session.rebind(bindings)?,
            }
        }
        session.advance(1)?;
    }
    Ok(())
}

/// What `session` admits through `after`, ended at tick `end`, and its hash.
fn finish(
    session: &mut Session,
    after: &Steps,
    end: u64,
) -> Result<(Vec<InputEvent>, u64), String> {
    let _recording = session.read(|sim| sim.record_inputs())?;
    drive(session, after, end)?;
    let queued = session.read(|sim| sim.inputs_queued(0))?;
    let admitted = queued?.into_iter().map(|(_, event)| event).collect();
    Ok((admitted, session.hash()?))
}

/// `before` runs to tick `at`; then `after` runs to `end`, once without stopping
/// and once after `stop` under `seed`.
fn survives(seed: Option<Seed>, stop: Stop, bindings: &Bindings, cases: [&Steps; 2]) -> Check {
    rebound_survives(seed, stop, [bindings; 2], cases)
}

/// As `survives`, where the bindings are rebound by tick `at` to `bindings[1]`,
/// which the host gives the session it loads into.
fn rebound_survives(
    seed: Option<Seed>,
    stop: Stop,
    bindings: [&Bindings; 2],
    cases: [&Steps; 2],
) -> Check {
    let ([bindings, rebound], [before, after], at) = (bindings, cases, 3);
    let end = after.iter().map(|(t, _)| t + 2).max().unwrap_or(at + 2);
    let mut unbroken = session(None, bindings)?;
    drive(&mut unbroken, before, at)?;
    let held = unbroken.held().to_vec();
    let (want, unbroken_hash) = finish(&mut unbroken, after, end)?;
    let mut stopped = session(seed, bindings)?;
    match stop {
        Stop::Load => {
            drive(&mut stopped, before, at)?;
            let (save, held) = (stopped.save()?, stopped.held().to_vec());
            stopped = session(seed, rebound)?;
            stopped.load(&save)?;
            stopped.resume(held)?;
        }
        Stop::Rewind => {
            drive(&mut stopped, before, at)?;
            stopped.hold()?;
            stopped.advance(2)?;
            stopped.device(D::Focus(true))?;
            stopped.rewind()?;
        }
    }
    if stopped.held() != held {
        let resumed = stopped.held();
        return Err(format!("after a {stop:?}, held {resumed:?}, not {held:?}"));
    }
    let (got, hash) = finish(&mut stopped, after, end)?;
    for (n, want) in want.iter().enumerate() {
        if got.get(n) != Some(want) {
            let got = got.get(n);
            return Err(format!(
                "after a {stop:?}, input {n} was {got:?}, not {want:?}"
            ));
        }
    }
    match (got.len() == want.len(), hash == unbroken_hash) {
        (true, true) => Ok(()),
        _ => Err(format!("after a {stop:?}, admitted {got:?} and hashes {hash:016x}; one that never stopped admitted {want:?} and hashes {unbroken_hash:016x}")),
    }
}

/// `check` holds after a load and after a rewind.
fn both(check: impl Fn(Option<Seed>, Stop) -> Check) {
    let failed: Vec<String> = [Stop::Load, Stop::Rewind]
        .into_iter()
        .filter_map(|stop| check(None, stop).err())
        .collect();
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// `check` under `seed` is refused after a load and after a rewind, for `why`.
#[cfg(debug_assertions)]
fn refused(check: impl Fn(Option<Seed>, Stop) -> Check, seed: Seed, why: &str) {
    for stop in [Stop::Load, Stop::Rewind] {
        let error = check(Some(seed), stop).expect_err("the seeded mutation was not refused");
        assert!(error.contains(why), "refused for another reason: {error}");
    }
}

fn pointer(tick: u64, points: [f64; 2], phase: PointerPhase) -> (u64, Step) {
    (tick, Step::Device(script::page(points, phase)))
}

/// A contact pressed at tick 0 and dragged at 1, then dragged and lifted.
fn dragged(seed: Option<Seed>, stop: Stop) -> Check {
    use PointerPhase::{Down, Move, Up};
    let before = [
        pointer(0, [10.0, 20.0], Down),
        pointer(1, [30.0, 40.0], Move),
    ];
    let after = [pointer(3, [50.0, 60.0], Move), pointer(4, [50.0, 60.0], Up)];
    survives(seed, stop, &script::bindings(), [&before, &after])
}

/// The same contact, cancelled where it was last read when focus is lost.
fn dragged_then_unfocused(seed: Option<Seed>, stop: Stop) -> Check {
    use PointerPhase::{Down, Move};
    let before = [
        pointer(0, [10.0, 20.0], Down),
        pointer(1, [30.0, 40.0], Move),
    ];
    let lost = [
        (3, Step::Device(D::Focus(false))),
        pointer(4, [50.0, 60.0], Move),
    ];
    survives(seed, stop, &script::bindings(), [&before, &lost])
}

#[test]
fn a_dragged_contact_goes_on_after_a_load_and_a_rewind() {
    both(dragged);
}

#[test]
fn a_dragged_contact_is_cancelled_after_a_load_and_a_rewind() {
    both(dragged_then_unfocused);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_contact_resumed_as_it_was_last_read_is_refused() {
    refused(dragged, Seed::ContactResumedAsRead, "input 0 was");
    refused(
        dragged_then_unfocused,
        Seed::ContactResumedAsRead,
        "input 0 was",
    );
}

fn pad(tick: u64, index: u32, event: Pad) -> (u64, Step) {
    (tick, Step::Device(D::Pad(index, event)))
}

fn south(tick: u64, index: u32, down: bool) -> (u64, Step) {
    pad(tick, index, Pad::Button(GamepadButton::South, down))
}

fn stick(tick: u64, index: u32, x: f32) -> (u64, Step) {
    pad(tick, index, Pad::Axis(GamepadAxis::LeftX, x))
}

/// A pad's bound button held across the stop, then released and pressed again.
fn button(seed: Option<Seed>, stop: Stop) -> Check {
    let before = [pad(0, 0, Pad::Joined(Player(0))), south(1, 0, true)];
    let after = [south(3, 0, false), south(4, 0, true)];
    survives(seed, stop, &script::bindings(), [&before, &after])
}

/// A stick pushed past its dead zone across the stop, then brought into the dead
/// zone, which steers by zero, and centred.
fn axis(seed: Option<Seed>, stop: Stop) -> Check {
    let before = [pad(0, 0, Pad::Joined(Player(0))), stick(1, 0, 0.75)];
    let after = [stick(3, 0, 0.2), stick(4, 0, 0.0), stick(5, 0, -0.5)];
    survives(seed, stop, &script::bindings(), [&before, &after])
}

#[test]
fn a_pads_held_button_goes_on_after_a_load_and_a_rewind() {
    both(button);
}

#[test]
fn a_pads_pushed_stick_goes_on_after_a_load_and_a_rewind() {
    both(axis);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_pads_buttons_not_held_are_refused() {
    refused(button, Seed::PadButtonsNotHeld, "PadButton(0, South)]");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_pads_axes_not_held_are_refused() {
    refused(axis, Seed::PadAxesNotHeld, "PadAxis(0, LeftX, 0.75)]");
}

/// A pad that left while holding, which joins again after the stop and presses.
fn left(seed: Option<Seed>, stop: Stop) -> Check {
    let joined = Pad::Joined(Player(0));
    let before = [pad(0, 0, joined), south(0, 0, true), pad(1, 0, Pad::Left)];
    let after = [pad(3, 0, joined), south(3, 0, true), south(4, 0, false)];
    survives(seed, stop, &script::bindings(), [&before, &after])
}

#[test]
fn a_pad_that_left_while_holding_is_not_resumed() {
    both(left);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_pad_that_left_held_is_refused() {
    refused(left, Seed::LeftPadHeld, "held [");
}

/// A stick pushed, then rebound to another action, which lets go of it: pushed
/// where it was after the stop, it steers the new action as it would have.
fn rebound(seed: Option<Seed>, stop: Stop) -> Check {
    let mut bindings = exact_game_drift::bindings();
    let axis = exact_game_input::AxisConfig::new(0.25, 1.0).map_err(|e| e.to_string())?;
    let bound = bindings.bind_axis(Player(0), "turn", "GamepadLeftStick", axis);
    bound.map_err(|e| e.to_string())?;
    let joined = pad(0, 0, Pad::Joined(Player(0)));
    let rebind = (2, Step::Rebind(bindings.clone()));
    let before = [joined, stick(0, 0, 0.75), south(1, 0, true), rebind];
    let after = [stick(3, 0, 0.75), south(3, 0, false)];
    let bindings = [&script::bindings(), &bindings];
    rebound_survives(seed, stop, bindings, [&before, &after])
}

#[test]
fn a_rebinding_lets_go_of_a_pads_stick_across_a_load_and_a_rewind() {
    both(rebound);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_rebinding_that_keeps_a_stick_held_is_refused() {
    refused(rebound, Seed::RebindKeepsAxes, "PadAxis(0, LeftX, 0.75)");
}

/// Two pads, joined in the order 2 then 0, to players one and zero, each holding
/// its south button and pad 0 its stick; then each lets go.
fn two(seed: Option<Seed>, stop: Stop) -> Check {
    let mut bindings = script::bindings();
    let gust = bindings.bind_action(Player(1), "gust", "GamepadSouth");
    gust.map_err(|e| e.to_string())?;
    let before = [
        pad(0, 2, Pad::Joined(Player(1))),
        pad(0, 0, Pad::Joined(Player(0))),
        south(1, 2, true),
        south(1, 0, true),
        stick(1, 0, 0.75),
    ];
    let after = [south(3, 2, false), south(3, 0, false), stick(4, 0, 0.0)];
    survives(seed, stop, &bindings, [&before, &after])
}

#[test]
fn two_pads_go_on_after_a_load_and_a_rewind() {
    both(two);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_pads_resumed_to_one_player_are_refused() {
    refused(two, Seed::PadsResumedOnePlayer, "input 0 was");
}

/// Resume data from before pads were held, which lists none, resumes no pad.
#[test]
fn resume_data_that_lists_no_pad_resumes_none() {
    let bindings = script::bindings();
    let mut first = session(None, &bindings).unwrap();
    drive(
        &mut first,
        &[(0, Step::Device(D::Key("KeyD".into(), true)))],
        2,
    )
    .unwrap();
    let save = first.save().unwrap();
    let mut second = session(None, &bindings).unwrap();
    second.load(&save).unwrap();
    second.resume(vec![Held::Key("KeyD".into())]).unwrap();
    assert_eq!(&second.held()[1..], [Held::Key("KeyD".into())]);
    let absent = second.device(D::Pad(0, Pad::Button(GamepadButton::South, true)));
    assert_eq!(absent.expect_err("a pad not resumed").code(), "E0182");
}

/// Resume data that joins a pad twice, or holds a control of a pad it has not
/// joined, is refused before anything changes.
fn checked(seed: Option<Seed>) -> Check {
    let mut session = session(seed, &script::bindings())?;
    drive(
        &mut session,
        &[(0, Step::Device(D::Key("KeyD".into(), true)))],
        1,
    )?;
    let joined = Held::Pad(0, Player(0));
    let button = Held::PadButton(0, GamepadButton::South);
    for (held, code) in [
        (vec![joined.clone(), joined.clone()], "E0181"),
        (vec![button, joined], "E0182"),
    ] {
        match session.resume(held.clone()) {
            Err(refusal) if refusal.code() == code => {}
            other => return Err(format!("resume data {held:?} was taken: {other:?}")),
        }
    }
    match session.held() {
        [Held::Bindings(_), Held::Key(code)] if code == "KeyD" => Ok(()),
        held => Err(format!("refused resume data left {held:?} held")),
    }
}

#[test]
fn resume_data_that_joins_a_pad_twice_or_holds_an_absent_pad_is_refused() {
    checked(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_resume_data_told_unchecked_is_refused() {
    let error = checked(Some(Seed::ResumeDataUnchecked)).expect_err("not refused");
    assert!(
        error.contains("was taken"),
        "refused for another reason: {error}"
    );
}
