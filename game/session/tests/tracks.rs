//! A look's track keeps a view wanting frames until it ends, in every build
//! (LLP 1183.008.004 G5): through the tick its last track ends and not after the
//! next has run, a start at a phase counting its last tick, the later of two
//! looks, nothing once the look is gone, a track in a view's overlay as one in
//! the world's, and nothing while the world is paused. Each `seeded_` test is a
//! failure the check refuses.
use exact_game_core::data;
use exact_game_core::math::Pose;
use exact_game_core::{components, Camera, Curve, Data, Game, Identity, Input, Lens, Phase};
use exact_game_core::{Entity, Present, Registration, Settings, Tick, Track, ViewId, World};
use exact_game_core::{InputEvent, InputKind, Player, Read, ViewTick};
use exact_game_session::{Origin, Session};

const VIEW: ViewId = ViewId(0);

/// A bell whose ring is a track: it starts at `start` and `phase`, runs `ticks`,
/// and the bell is gone once tick `gone` has run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Bell {
    pub start: u64,
    pub phase: u16,
    pub ticks: u32,
    pub gone: u64,
}

/// A bell's ring, which presentation writes once.
#[derive(Clone, Debug, PartialEq)]
pub struct Ring(pub Track<f32>);

/// Where the rings are declared: in the view's overlay, the world presenting
/// none, or in the world's looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Mode {
    pub overlay: bool,
}

components! {
    saved: [Bell],
    resources: [Mode],
    tracks: [Ring(0)],
}

/// Which bells a run has.
#[derive(Clone, Debug, Default, PartialEq, Data)]
pub struct Args {
    #[data(owned)]
    pub bells: Vec<Bell>,
    /// The rings are declared in the view's overlay, and the world presents none.
    pub overlay: bool,
    /// The world's pause.
    pub paused: bool,
}

/// The game; `SEED` names a seeded deadline (`exact_game_core::DeadlineFault`).
pub struct Bells<const SEED: u8>;

impl<const SEED: u8> Game for Bells<SEED> {
    type Args = Args;
    fn registration() -> Registration {
        let registration = Registration::new().list(list()).pause("paused");
        #[cfg(debug_assertions)]
        let registration = match SEED {
            1 => registration.seed_deadlines(exact_game_core::DeadlineFault::OneTickEarly),
            2 => registration.seed_deadlines(exact_game_core::DeadlineFault::KeptAfterRemoval),
            3 => registration.seed_deadlines(exact_game_core::DeadlineFault::MovesWhilePaused),
            4 => registration.seed_deadlines(exact_game_core::DeadlineFault::IgnoresOverlay),
            _ => registration,
        };
        registration
    }
    fn setup(w: &mut World, args: &Args) {
        w.insert_resource(Mode {
            overlay: args.overlay,
        });
        for bell in &args.bells {
            w.spawn(*bell);
        }
    }
    fn tick(w: &mut World, _: &Input, _: &Args) {
        let now = w.tick().0;
        let mut bells = w.query::<&Bell>();
        let gone: Vec<Entity> = bells
            .iter()
            .filter(|(_, b)| b.gone <= now)
            .map(|(e, _)| e)
            .collect();
        drop(bells);
        for entity in gone {
            w.despawn(entity);
        }
    }
    fn view(w: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(4.0)));
        if w.resource::<Mode>().overlay {
            for (entity, bell) in w.query::<&Bell>().iter() {
                v.look(entity, ring(bell));
            }
        }
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        if w.resource::<Mode>().overlay {
            return;
        }
        p.each::<Bell>(w, |_, bell, out| {
            out.look(ring(bell));
        });
    }
}

fn ring(bell: &Bell) -> Ring {
    Ring(Track {
        value: 0.0,
        target: 1.0,
        start: Tick(bell.start),
        phase: Phase::from_bits(bell.phase),
        ticks: bell.ticks,
        curve: Curve::Linear,
    })
}

fn bell(start: u64, phase: u16, ticks: u32, gone: u64) -> Bell {
    Bell {
        start,
        phase,
        ticks,
        gone,
    }
}

/// Runs the bells tick by tick through tick 70, drawing each tick's frame so the
/// renderer has nothing left to draw, and says where the view's wanting a frame
/// differs from what the bells' tracks need: through the latest end of a bell not
/// gone, and not after.
fn wants_through_each_end<const SEED: u8>(bells: &[Bell], overlay: bool) -> Result<(), String> {
    let mut session = Session::new(1, 0);
    let args = data::encode(&Args {
        bells: bells.to_vec(),
        overlay,
        paused: false,
    });
    let origin = Origin::of::<Bells<SEED>>(Identity::default(), args, 7, |_| {});
    session.make(|| Ok(origin)).map_err(|e| format!("{e:?}"))?;
    session
        .attach(VIEW, [64.0, 64.0], 1.0)
        .map_err(|e| format!("{e:?}"))?;
    for _ in 0..70 {
        session.advance(1).map_err(|e| format!("{e:?}"))?;
        session.frame(VIEW, 1.0).map_err(|e| format!("{e:?}"))?;
        let ran = session.next_tick().expect("made").0 - 1;
        // A bell's track ends at its start, its ticks and a fractional start's last tick.
        let end = |b: &Bell| b.start + u64::from(b.ticks) + u64::from(b.phase != 0);
        let latest = bells.iter().filter(|b| b.gone > ran).map(end).max();
        let wanted = latest.is_some_and(|end| end >= ran);
        let wants = session.wants_frame(VIEW).map_err(|e| format!("{e:?}"))?;
        if wants != wanted {
            return Err(format!(
                "after tick {ran} ran, the view wants a frame: {wants}; the tracks end at {latest:?}"
            ));
        }
    }
    Ok(())
}

/// Each case, as the check runs it.
fn every_case<const SEED: u8>() -> Result<(), String> {
    let never = u64::MAX;
    // Each case in the world's looks, then in the view's overlay alone.
    for overlay in [false, true] {
        // A track that ends at tick 40.
        wants_through_each_end::<SEED>(&[bell(30, 0, 10, never)], overlay)?;
        // A start at a phase: its last tick is 41.
        wants_through_each_end::<SEED>(&[bell(30, 0x8000, 10, never)], overlay)?;
        // The look is gone at tick 20, long before its track ends.
        wants_through_each_end::<SEED>(&[bell(10, 0, 40, 20)], overlay)?;
        // Two looks keep the later; once it is gone, the earlier.
        let two = [bell(30, 0, 10, never), bell(40, 0, 15, never)];
        wants_through_each_end::<SEED>(&two, overlay)?;
        let two = [bell(30, 0, 10, never), bell(40, 0, 15, 45)];
        wants_through_each_end::<SEED>(&two, overlay)?;
    }
    Ok(())
}

#[test]
fn a_view_wants_frames_through_each_tracks_end_and_not_after() {
    every_case::<0>().unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_deadline_one_tick_early_is_refused() {
    let error = every_case::<1>().expect_err("the seeded deadline was not refused");
    assert!(error.contains("after tick 40 ran"), "{error}");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_deadline_kept_after_its_look_is_gone_is_refused() {
    let error = every_case::<2>().expect_err("the seeded deadline was not refused");
    assert!(error.contains("after tick 20 ran"), "{error}");
}

/// A world paused at tick 10 with a track that ends at 40 draws what it owes and
/// rests; resumed, its track runs on, and its view wants frames through 40 and
/// not after.
fn rests_while_paused<const SEED: u8>() -> Result<(), String> {
    let e = |e: exact_game_session::Refusal| format!("{e:?}");
    let mut session = Session::new(1, 0);
    let mut args = Args {
        bells: vec![bell(0, 0, 40, u64::MAX)],
        overlay: false,
        paused: false,
    };
    let origin = Origin::of::<Bells<SEED>>(Identity::default(), data::encode(&args), 7, |_| {});
    session.make(|| Ok(origin)).map_err(e)?;
    session.attach(VIEW, [64.0, 64.0], 1.0).map_err(e)?;
    let set = |session: &mut Session, args: &Args| {
        let at = session.next_tick().expect("made");
        let kind = InputKind::Arguments(data::encode(args));
        let player = Player(0);
        session.input(InputEvent { at, player, kind }).map_err(e)
    };
    session.advance(10).map_err(e)?;
    args.paused = true;
    set(&mut session, &args)?;
    for _ in 0..5 {
        session.advance(1).map_err(e)?;
        session.frame(VIEW, 1.0).map_err(e)?;
    }
    let paused = session
        .read(|sim| (sim.is_paused(), sim.tick()))
        .map_err(e)?;
    if paused != (true, Tick(10)) {
        return Err(format!("the pause holds at {paused:?}"));
    }
    if session.wants_frame(VIEW).map_err(e)? || session.wants() || !session.rest(false) {
        return Err("a paused world with a settled frame does not rest".into());
    }
    args.paused = false;
    set(&mut session, &args)?;
    session.wake();
    for _ in 0..35 {
        session.advance(1).map_err(e)?;
        session.frame(VIEW, 1.0).map_err(e)?;
        let ran = session.next_tick().expect("made").0 - 1;
        let wants = session.wants_frame(VIEW).map_err(e)?;
        if wants != (ran <= 40) {
            return Err(format!(
                "resumed, after tick {ran} ran, the view wants a frame: {wants}"
            ));
        }
    }
    Ok(())
}

#[test]
fn a_paused_world_rests_and_its_track_runs_on_when_resumed() {
    rests_while_paused::<0>().unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_tracks_that_move_while_paused_are_refused() {
    let error = rests_while_paused::<3>().expect_err("moving while paused was not refused");
    assert!(error.contains("does not rest"), "{error}");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_overlay_that_keeps_no_deadline_is_refused() {
    let error = every_case::<4>().expect_err("an overlay's track was not kept");
    assert!(
        error.contains("after tick 0 ran, the view wants a frame: false"),
        "{error}"
    );
}

/// A game that registers no track list keeps no deadline: its store has none to
/// give, whatever its looks.
#[test]
fn a_game_with_no_track_list_has_no_deadline() {
    let mut session = Session::new(1, 0);
    let args = data::encode(&exact_game_drift::Args::default());
    let origin = Origin::of::<exact_game_drift::Drift>(Identity::default(), args, 7, |_| {});
    session.make(|| Ok(origin)).unwrap();
    session.advance(3).unwrap();
    let until = session.read(|sim| sim.looks_until()).unwrap();
    assert_eq!(until, None);
}
