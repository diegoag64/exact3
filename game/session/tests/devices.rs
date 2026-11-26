//! The session's device rules (`Session::devices`, `device`, `rebind`, `resume`):
//! what a script of device events admits, what is held across a load, a rewind and
//! a rebuilt device, and the work one event costs. Each `seeded_` test is a
//! mutation the check beside it must refuse.
mod script;

use exact_game_core::{data, Identity, InputEvent, InputKind, Player, PointerPhase, Tick};
use exact_game_drift::{Args, Drift, SEED};
use exact_game_session::{Bindings, DeviceEvent as D, Held, Origin, Seed, Session};
use script::{Step, POINTS, SCALE, VIEW};

type Check = Result<(), String>;

/// The fixture in a session with a view and the device rules under `bindings`.
pub fn session(seed: Option<Seed>, bindings: Bindings) -> Result<Session, String> {
    let mut session = Session::new(1, 0);
    session.seed = seed;
    let args = data::encode(&Args::default());
    session.make(|| Ok(Origin::of::<Drift>(Identity::default(), args, SEED, |_| {})))?;
    session.attach(VIEW, POINTS, SCALE)?;
    session.devices(bindings)?;
    Ok(session)
}

/// The inputs admitted since `recording` began.
fn admitted(session: &mut Session) -> Result<Vec<InputEvent>, String> {
    let queued = session.read(|sim| sim.inputs_queued(0))?;
    Ok(queued?.into_iter().map(|(_, event)| event).collect())
}

/// Runs the script directly on a session; returns what it admitted.
fn direct(seed: Option<Seed>) -> Result<Vec<InputEvent>, String> {
    let mut session = session(seed, script::bindings())?;
    let _recording = session.read(|sim| sim.record_inputs())?;
    let mut steps = script::script().into_iter().peekable();
    for tick in 0..16 {
        while let Some((_, step)) = steps.next_if(|(at, _)| *at == tick) {
            match step {
                Step::Device(event) => session.device(event)?,
                Step::Rebind(bindings) => session.rebind(bindings)?,
            }
        }
        session.advance(1)?;
    }
    admitted(&mut session)
}

fn script_check(seed: Option<Seed>) -> Check {
    let (got, want) = (direct(seed)?, script::expected());
    for (at, want) in want.iter().enumerate() {
        let got = got.get(at);
        if got != Some(want) {
            return Err(format!("input {at} was {got:?}, not {want:?}"));
        }
    }
    match got.len() == want.len() {
        true => Ok(()),
        false => Err(format!("{} inputs, not {}: {got:?}", got.len(), want.len())),
    }
}

#[cfg(debug_assertions)]
fn refused(check: Check, why: &str) {
    let error = check.expect_err("the seeded mutation was not refused");
    assert!(error.contains(why), "refused for another reason: {error}");
}

#[test]
fn a_script_of_device_events_admits_what_the_bindings_say_at_each_tick() {
    script_check(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_event_stamped_late_is_refused() {
    refused(script_check(Some(Seed::StampLate)), "input 0 was");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_focus_loss_that_releases_nothing_is_refused() {
    refused(script_check(Some(Seed::FocusKeepsHeld)), "input 3 was");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_half_rounded_away_from_zero_is_refused() {
    refused(script_check(Some(Seed::PointerRoundsAway)), "input 5 was");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_pads_events_on_the_keyboard_are_refused() {
    refused(script_check(Some(Seed::PadOnKeys)), "input 7 was");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_rebinding_that_admits_no_release_is_refused() {
    refused(script_check(Some(Seed::RebindDropsReleases)), "input 9 was");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_pad_that_leaves_releasing_nothing_is_refused() {
    refused(script_check(Some(Seed::LeaveForgets)), "input 11 was");
}

/// A session the device rules are not installed on takes no device event; one
/// installed on refuses a pad that joins twice and an event of a pad not joined.
#[test]
fn a_session_without_device_rules_refuses_every_device_event() {
    let mut bare = Session::new(1, 0);
    let args = data::encode(&Args::default());
    bare.make(|| Ok(Origin::of::<Drift>(Identity::default(), args, SEED, |_| {})))
        .unwrap();
    let _recording = bare.read(|sim| sim.record_inputs()).unwrap();
    for event in [D::Key("KeyD".into(), true), D::Focus(false)] {
        let refusal = bare.device(event).expect_err("a device event was taken");
        assert_eq!(refusal.code(), "E0180");
    }
    let refusal = bare
        .rebind(Bindings::new())
        .expect_err("a rebinding was taken");
    assert_eq!(refusal.code(), "E0180");
    assert!(admitted(&mut bare).unwrap().is_empty() && bare.held().is_empty());
    let mut session = session(None, script::bindings()).unwrap();
    let pad = |event| D::Pad(0, event);
    let left = session.device(pad(exact_game_session::Pad::Left));
    assert_eq!(left.expect_err("a pad not joined left").code(), "E0182");
    let joined = exact_game_session::Pad::Joined(Player(0));
    session.device(pad(joined)).unwrap();
    let twice = session.device(pad(joined));
    assert_eq!(twice.expect_err("a pad joined twice").code(), "E0181");
}

// What is held survives a load, a rewind and a rebuilt device, with no second
// press admitted.

/// What `session` holds after the digest of its bindings, which leads it.
pub fn holding(session: &Session) -> &[Held] {
    match session.held() {
        [Held::Bindings(_), rest @ ..] => rest,
        all => all,
    }
}

fn key(session: &mut Session, down: bool) -> Check {
    Ok(session.device(D::Key("KeyD".into(), down))?)
}

/// What a session admits from `then` on, given what it held, and its hash after.
fn after(
    session: &mut Session,
    then: impl FnOnce(&mut Session) -> Check,
) -> Result<(Vec<InputEvent>, u64), String> {
    let _recording = session.read(|sim| sim.record_inputs())?;
    after_recorded(session, then)
}

fn after_recorded(
    session: &mut Session,
    then: impl FnOnce(&mut Session) -> Check,
) -> Result<(Vec<InputEvent>, u64), String> {
    then(session)?;
    session.advance(2)?;
    Ok((admitted(session)?, session.hash()?))
}

fn release(tick: u64) -> Vec<InputEvent> {
    let kind = InputKind::Released("right".into());
    vec![InputEvent {
        at: Tick(tick),
        player: Player(0),
        kind,
    }]
}

/// D pressed at tick 0 and held to tick 2, saved with what is held, then loaded by
/// another session that resumes it: D's release is admitted once, no press, and
/// the world hashes as one that never stopped.
fn load(seed: Option<Seed>) -> Check {
    let mut first = session(None, script::bindings())?;
    key(&mut first, true)?;
    first.advance(2)?;
    let (save, held) = (first.save()?, first.held().to_vec());
    if holding(&first) != [Held::Key("KeyD".into())] {
        return Err(format!("the save holds {held:?}"));
    }
    let (_, unbroken) = after(&mut first, |s| key(s, false))?;
    let mut second = session(seed, script::bindings())?;
    second.load(&save)?;
    second.resume(held)?;
    let (got, hash) = after(&mut second, |s| key(s, false))?;
    if got != release(2) || hash != unbroken {
        return Err(format!(
            "after a load and a resume, admitted {got:?} and hashes {hash:016x}; one that never stopped {unbroken:016x}"
        ));
    }
    Ok(())
}

#[test]
fn what_is_held_survives_a_load_with_no_second_press() {
    load(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_resume_that_presses_again_is_refused() {
    refused(load(Some(Seed::ResumeAdmits)), "after a load and a resume");
}

/// A load the host resumes nothing after holds nothing: D, pressed before a save
/// of tick 0 that held nothing is loaded, releases nothing.
fn load_forgets(seed: Option<Seed>) -> Check {
    let mut session = session(seed, script::bindings())?;
    let save = session.save()?;
    key(&mut session, true)?;
    session.advance(2)?;
    session.load(&save)?;
    let (got, _) = after(&mut session, |s| key(s, false))?;
    match got.is_empty() && holding(&session).is_empty() {
        true => Ok(()),
        false => Err(format!("a load kept what was held before it: {got:?}")),
    }
}

#[test]
fn a_load_starts_the_device_rules_over() {
    load_forgets(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_load_that_keeps_the_rules_of_the_world_it_replaced_is_refused() {
    refused(
        load_forgets(Some(Seed::LoadKeepsDevices)),
        "a load kept what was held",
    );
}

/// D pressed at tick 0, a checkpoint at 1, A pressed at 3, the world rewound to 1
/// and a tick run: D's release at 2 is admitted once, A's press is not admitted
/// again, and the world hashes as one released at 2 that never went back.
fn rewind(seed: Option<Seed>) -> Check {
    let mut unbroken = session(None, script::bindings())?;
    key(&mut unbroken, true)?;
    unbroken.advance(2)?;
    let (_, want) = after(&mut unbroken, |s| key(s, false))?;
    let mut session = session(seed, script::bindings())?;
    key(&mut session, true)?;
    session.advance(1)?;
    let _recording = session.read(|sim| sim.record_inputs())?;
    session.hold()?;
    session.advance(2)?;
    session.device(D::Key("KeyA".into(), true))?;
    session.advance(1)?;
    let (got, hash) = after_recorded(&mut session, |s| {
        s.rewind()?;
        s.advance(1)?;
        key(s, false)
    })?;
    if got != release(2) || hash != want {
        return Err(format!(
            "after a rewind, admitted {got:?} and hashes {hash:016x}; one that never went back {want:016x}"
        ));
    }
    Ok(())
}

#[test]
fn what_is_held_survives_a_rewind_with_no_second_press() {
    rewind(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_rewind_that_forgets_what_is_held_is_refused() {
    refused(rewind(Some(Seed::RewindForgetsHeld)), "after a rewind");
}

/// D pressed and held while the device is lost and its resources made again: D's
/// release is admitted once.
fn rebuilt(seed: Option<Seed>) -> Check {
    let mut session = session(seed, script::bindings())?;
    key(&mut session, true)?;
    session.advance(1)?;
    let (got, _) = after(&mut session, |s| {
        s.rebuild(2)?;
        key(s, false)
    })?;
    match got == release(1) {
        true => Ok(()),
        false => Err(format!("after a rebuilt device, admitted {got:?}")),
    }
}

#[test]
fn what_is_held_survives_a_rebuilt_device() {
    rebuilt(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_rebuild_that_forgets_what_is_held_is_refused() {
    refused(
        rebuilt(Some(Seed::RebuildForgetsHeld)),
        "after a rebuilt device",
    );
}

/// A contact is kept from its down at its latest position: what a save's resume
/// data says, so a load knows where it is.
fn contact(seed: Option<Seed>) -> Check {
    let mut session = session(seed, script::bindings())?;
    session.device(script::page([10.0, 20.0], PointerPhase::Down))?;
    session.device(script::page([30.0, 40.0], PointerPhase::Move))?;
    match holding(&session) {
        [Held::Contact(pointer)] if pointer.position == [30 * 64, 40 * 64] => {}
        held => return Err(format!("a contact dragged to (30, 40) is held as {held:?}")),
    }
    session.device(script::page([30.0, 40.0], PointerPhase::Up))?;
    match holding(&session).is_empty() {
        true => Ok(()),
        false => Err("a contact that ended is held".into()),
    }
}

#[test]
fn a_contact_is_held_where_it_was_last_read_until_it_ends() {
    contact(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_contact_kept_where_it_was_pressed_is_refused() {
    refused(
        contact(Some(Seed::ContactKeepsPress)),
        "is held as [Contact",
    );
}

// The work of one event: the bindings of its control, not all of them (LLP 1177.010
// W10). Bound before the run: a key's press and release visit its one binding
// each; a pointer's move visits none.

/// `n` actions, each bound to a key of its own.
#[cfg(debug_assertions)]
fn sized(n: usize) -> Bindings {
    let names = ('A'..='Z').map(|c| format!("Key{c}"));
    let names = names.chain((0..10).map(|d| format!("Digit{d}")));
    let names = names.chain((0..10).map(|d| format!("Numpad{d}")));
    let names = names.chain((1..=24).map(|f| format!("F{f}")));
    let mut bindings = Bindings::new();
    for (at, key) in names.take(n).enumerate() {
        let bound = bindings.bind_action(Player(0), &format!("a{at}"), &key);
        bound.unwrap();
    }
    bindings
}

#[cfg(debug_assertions)]
fn work(seed: Option<Seed>) -> Check {
    for n in [8, 64] {
        let mut session = session(seed, sized(n))?;
        let before = session.binding_visits();
        for down in [true, false, true, false] {
            session.device(D::Key("KeyA".into(), down))?;
        }
        let keys = session.binding_visits() - before;
        session.device(script::page([1.0, 1.0], PointerPhase::Down))?;
        let before = session.binding_visits();
        for at in 0..16 {
            session.device(script::page([at as f64, 1.0], PointerPhase::Move))?;
        }
        let moves = session.binding_visits() - before;
        if keys > 4 || moves > 0 {
            return Err(format!(
                "with {n} bindings, four key events visited {keys} bindings and sixteen moves {moves}; the bound is 4 and 0"
            ));
        }
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn one_event_visits_only_the_bindings_of_its_control_at_two_sizes() {
    work(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_hub_that_visits_every_binding_is_refused() {
    refused(work(Some(Seed::HubScansAll)), "with 8 bindings");
}
