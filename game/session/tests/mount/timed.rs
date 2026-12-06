//! A timed advance (`Session::advance_timed`) leaves a resting session as an
//! untimed advance does: each view's own camera is looked at again, and the
//! clock presents the new tick between its last two.
use super::*;
use exact_game_core::data::refusal::Fragment;
use exact_game_core::Sim;
use exact_game_session::{Seed, Tape};

/// A tape that refuses each tick from its `refuses`th on, counted from one.
struct Refusing {
    told: u32,
    refuses: u32,
}

impl Tape for Refusing {
    fn input(&mut self, _: &mut Sim, _: exact_game_core::InputEvent) -> Result<(), Fragment> {
        Ok(())
    }
    fn before(&mut self, _: &mut Sim) -> Result<(), Fragment> {
        self.told += 1;
        match self.told >= self.refuses {
            true => Err(Fragment::new("refused".into(), "E0000", vec![])),
            false => Ok(()),
        }
    }
    fn after(&mut self, _: &mut Sim) -> Result<(), Fragment> {
        Ok(())
    }
    fn detach(&mut self, _: Option<&Sim>) {}
    fn attach(&mut self, _: &Sim) -> Result<(), Fragment> {
        Ok(())
    }
}

/// Two views of a camera each tick moves, at rest, then advanced by `advance`
/// on the timed path: what fails, if anything, of what the session must show.
fn timed_after_rest(seed: Option<Seed>, advance: Advance) -> Result<(), String> {
    let mut session = tick_camera_session();
    session.seed = seed;
    let other = ViewId(7);
    for id in [VIEW, other] {
        session.attach(id, PORTRAIT, SCALE).map_err(String::from)?;
    }
    session.advance(1).map_err(String::from)?;
    for id in [VIEW, other] {
        session.frame(id, 1.0).map_err(String::from)?;
    }
    if !session.rest(false) || session.wants() {
        return Err("the drawn session did not rest".into());
    }
    let ran = match advance {
        Advance::Untaped => session.advance_timed(1).map(drop),
        Advance::Taped { refuses } => {
            let tape = |_: &mut Sim| Ok(Box::new(Refusing { told: 0, refuses }) as Box<dyn Tape>);
            session.tape(tape).map_err(String::from)?;
            session.advance_timed(2).map(drop)
        }
    };
    let tick = session.next_tick().ok_or("no world")?;
    match (advance, ran) {
        (Advance::Untaped, Ok(())) if tick == Tick(2) => {}
        (Advance::Taped { refuses: 2 }, Err(_)) if tick == Tick(2) => {}
        (Advance::Taped { refuses: 3 }, Ok(())) if tick == Tick(3) => {}
        (_, ran) => return Err(format!("{advance:?} ran to {tick:?}: {ran:?}")),
    }
    for id in [VIEW, other] {
        if !session.wants_frame(id).map_err(String::from)? {
            return Err(format!("{id:?} wants no frame of its moved camera"));
        }
    }
    if !session.wants() {
        return Err("the session wants no frame of the moved cameras".into());
    }
    let turn = session.live(123_000_000).map_err(String::from)?;
    if !turn.draw || turn.ticks != 0 || turn.phase >= 1.0 {
        return Err(format!(
            "the first turn after the ticks draws {} at phase {}",
            turn.draw, turn.phase
        ));
    }
    // The frame between the last two ticks shows the camera of the one before.
    let (frame, _) = session.frame(VIEW, turn.phase).map_err(String::from)?;
    let mut pose = Pose::IDENTITY;
    pose.translation.x = tick.0 as f32 - 1.0;
    check_presented_camera(&frame, Camera::new(pose, Lens::orthographic(4.0)))?;
    Ok(())
}

#[derive(Clone, Copy, Debug)]
enum Advance {
    Untaped,
    /// Two ticks, the tape refusing from its `refuses`th.
    Taped {
        refuses: u32,
    },
}

const ADVANCES: [Advance; 3] = [
    Advance::Untaped,
    Advance::Taped { refuses: 2 },
    Advance::Taped { refuses: 3 },
];

#[test]
fn a_timed_advance_after_rest_unsettles_each_view_and_the_clock() {
    for advance in ADVANCES {
        timed_after_rest(None, advance).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_timed_advance_left_settled_is_refused() {
    let refused = [
        (
            Seed::TimedViewsSettled,
            "the session wants no frame of the moved cameras",
        ),
        (
            Seed::TimedClockSettled,
            "the first turn after the ticks draws true at phase 1",
        ),
    ];
    for (seed, refusal) in refused {
        for advance in ADVANCES {
            let why = timed_after_rest(Some(seed), advance).unwrap_err();
            assert_eq!(why, refusal, "{seed:?}, {advance:?}");
        }
    }
}
