//! Resume data names the bindings it was made under: resumed under other bindings
//! it tells the hub nothing, so what the loaded world holds is released. Resume
//! data is checked before anything changes, and a table's digest is of what it
//! means. Each `seeded_` test is a mutation the check beside it must refuse.
mod script;

use exact_game_core::{data, Identity, InputEvent, InputKind, Player, Pointer, PointerPhase, Tick};
use exact_game_drift::{Args, Drift, SEED};
use exact_game_input::AxisConfig;
use exact_game_session::{Bindings, DeviceEvent as D, GamepadAxis, Held, Origin, Pad};
use exact_game_session::{Seed, Session};
use script::{POINTS, SCALE, VIEW};

type Check = Result<(), String>;

fn session(seed: Option<Seed>, bindings: Bindings) -> Result<Session, String> {
    let mut session = Session::new(1, 0);
    session.seed = seed;
    let args = data::encode(&Args::default());
    session.make(|| Ok(Origin::of::<Drift>(Identity::default(), args, SEED, |_| {})))?;
    session.attach(VIEW, POINTS, SCALE)?;
    session.devices(bindings)?;
    Ok(session)
}

/// The script's bindings with D moving left, not right, and the stick unbound.
fn rebound() -> Bindings {
    let mut bindings = Bindings::new();
    for (action, key) in [("right", "ArrowRight"), ("left", "KeyD"), ("gust", "Space")] {
        bindings.bind_action(Player(0), action, key).unwrap();
    }
    bindings
}

/// D pressed and the pad's stick pushed past its dead zone, then two ticks run.
fn held(session: &mut Session) -> Check {
    session.device(D::Key("KeyD".into(), true))?;
    session.device(D::Pad(0, Pad::Joined(Player(0))))?;
    session.device(D::Pad(0, Pad::Axis(GamepadAxis::LeftX, 0.75)))?;
    Ok(session.advance(2)?)
}

/// What `session` admits through `then` and two ticks after, and its hash.
fn after(
    session: &mut Session,
    then: impl FnOnce(&mut Session) -> Check,
) -> Result<(Vec<InputEvent>, u64), String> {
    let _recording = session.read(|sim| sim.record_inputs())?;
    then(session)?;
    session.device(D::Key("KeyD".into(), false))?;
    session.advance(2)?;
    let queued = session.read(|sim| sim.inputs_queued(0))?;
    let admitted = queued?.into_iter().map(|(_, event)| event).collect();
    Ok((admitted, session.hash()?))
}

fn released(tick: u64) -> Vec<InputEvent> {
    let at = |kind| InputEvent {
        at: Tick(tick),
        player: Player(0),
        kind,
    };
    let right = at(InputKind::Released("right".into()));
    vec![right, at(InputKind::Axis("steer".into(), [0.0; 2]))]
}

/// Held under the script's bindings and saved; the host rebinds D and unbinds the
/// stick, and a session under those loads the save and resumes its data: `right`
/// and `steer` are released at the next tick, D's release admits nothing, and the
/// world hashes as one whose run released both there.
fn load(seed: Option<Seed>) -> Check {
    let mut first = session(seed, script::bindings())?;
    held(&mut first)?;
    let (save, data) = (first.save()?, first.held().to_vec());
    let release = |s: &mut Session| {
        s.device(D::Key("KeyD".into(), false))?;
        Ok(s.device(D::Pad(0, Pad::Axis(GamepadAxis::LeftX, 0.0)))?)
    };
    let (_, unbroken) = after(&mut first, release)?;
    let mut second = session(seed, rebound())?;
    second.load(&save)?;
    let (got, hash) = after(&mut second, |s| Ok(s.resume(data)?))?;
    let rest = &second.held()[1..];
    if got != released(2) || hash != unbroken || !rest.is_empty() {
        return Err(format!("resumed under other bindings, admitted {got:?}, held {rest:?} and hashes {hash:016x}; one that released them {unbroken:016x}"));
    }
    Ok(())
}

#[test]
fn resume_data_under_other_bindings_resumes_nothing_and_releases_what_it_held() {
    load(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_resume_data_read_as_made_under_these_bindings_is_refused() {
    let error = load(Some(Seed::ResumeIgnoresBindings)).expect_err("not refused");
    assert!(error.contains("resumed under other bindings"), "{error}");
}

/// A table with a dead zone of `-0.0`, stored as text and parsed back, is the
/// same table to resume data: its digest is unchanged.
#[test]
fn a_negative_zero_dead_zone_digests_as_zero() {
    let mut bindings = Bindings::new();
    let config = AxisConfig {
        dead_zone: -0.0,
        scale: 1.0,
    };
    bindings
        .bind_axis(Player(0), "steer", "GamepadLeftStick", config)
        .unwrap();
    let parsed = Bindings::parse(&bindings.to_text()).unwrap();
    let digest = |bindings: Bindings| {
        let session = session(None, bindings).unwrap();
        session.held()[0].clone()
    };
    assert_eq!(digest(bindings), digest(parsed));
}

/// Resume data that contradicts itself, each with its refusal, given right after a
/// load: each is refused and leaves what is held as the load left it.
fn contradictory(seed: Option<Seed>) -> Check {
    let mut session = session(seed, script::bindings())?;
    held(&mut session)?;
    let (save, data) = (session.save()?, session.held().to_vec());
    session.load(&save)?;
    let was = session.held().to_vec();
    let (pad, axis) = (Held::Pad(0, Player(0)), GamepadAxis::LeftX);
    let contact = Held::Contact(Pointer {
        position: [64, 128],
        view_size: [544 * 64; 2],
        view: VIEW.0,
        phase: PointerPhase::Down,
        ray: None,
    });
    let cases = [
        (
            vec![
                pad.clone(),
                Held::PadAxis(0, axis, 0.5),
                Held::PadAxis(0, axis, 0.75),
            ],
            "E0185",
        ),
        (vec![pad.clone(), Held::PadAxis(0, axis, f32::NAN)], "E0186"),
        (vec![pad, Held::PadAxis(0, axis, 0.0)], "E0186"),
        (vec![contact.clone(), contact], "E0187"),
        ([&data[1..], &data[..1]].concat(), "E0188"),
    ];
    for (data, code) in cases {
        match session.resume(data.clone()) {
            Err(refusal) if refusal.code() == code => {}
            other => return Err(format!("resume data {data:?} was taken: {other:?}")),
        }
        if session.held() != was {
            return Err(format!(
                "refused resume data left {:?} held",
                session.held()
            ));
        }
    }
    Ok(())
}

#[test]
fn contradictory_resume_data_is_refused_and_changes_nothing() {
    contradictory(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_resume_data_unchecked_is_refused() {
    let error = contradictory(Some(Seed::ResumeDataUnchecked)).expect_err("not refused");
    assert!(error.contains("was taken"), "{error}");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_resume_data_checked_after_the_rules_start_over_is_refused() {
    let error = contradictory(Some(Seed::ResumeChecksLate)).expect_err("not refused");
    assert!(error.contains("refused resume data left"), "{error}");
}

#[cfg(debug_assertions)]
fn binding_refusal(seed: bool) {
    let mut session = session(None, script::bindings()).unwrap();
    let table = Bindings::parse_seeded(
        "p0 action jump Space\np0 action fire Space",
        exact_game_input::BindingsFault::AcceptAmbiguous,
    )
    .unwrap();
    let result = if seed {
        session.rebind_seeded_refusal(table)
    } else {
        session.rebind(table)
    };
    let error = result.unwrap_err();
    assert_eq!(error.code(), "E0183");
    let sentence = error.to_string();
    assert_eq!(sentence, "ambiguous binding for p0: `Space` (`fire`) vs `Space` (`jump`); remove one overlapping binding");
}

#[cfg(debug_assertions)]
#[test]
fn binding_refusal_keeps_its_exact_sentence_through_the_session() {
    binding_refusal(false);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_changed_session_binding_refusal_is_refused() {
    assert!(std::panic::catch_unwind(|| binding_refusal(true)).is_err());
}
