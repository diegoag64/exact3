//! The session the kept Lantern Field capsule records (`../lantern-field.capsule.hex`): the
//! check page records it in a delivery build, and its test natively.
use exact_game_core::{InputEvent, InputKind, Player, Sim, Tick};
use exact_game_lantern_field::{Args, LanternField, IDENTITY};
use exact_game_replay::Recorder;

/// The kept session's inputs, by tick.
const SCRIPT: [(u64, bool, &str); 5] = [
    (5, true, "right"),
    (40, false, "right"),
    (45, true, "up"),
    (80, false, "up"),
    (90, true, "ring"),
];

/// Lantern Field from its start, its keeper walking right, then up, then ringing the bell,
/// for 120 ticks with a hash every 8: the capsule's bytes; none where anything is refused.
pub fn record() -> Option<Vec<u8>> {
    let mut sim = Sim::new::<LanternField>(Args::default(), 7, IDENTITY).ok()?;
    let mut recorder = Recorder::start(&sim, 8).ok()?;
    for t in 0..120 {
        for (_, press, action) in SCRIPT.iter().filter(|s| s.0 == t) {
            let kind = match press {
                true => InputKind::Pressed((*action).into()),
                false => InputKind::Released((*action).into()),
            };
            let at = Tick(t);
            let event = InputEvent {
                at,
                player: Player(0),
                kind,
            };
            sim.input(event).ok()?;
        }
        sim.step(1);
        recorder.observe(&sim).ok()?;
    }
    Some(recorder.finish().ok()?.encode())
}

/// The kept session recorded as a host records it under a policy, through a history
/// (`history`) or a rolling recorder (`rolling`): the capsule's bytes. Built only for the
/// check page's readings of what each adds (`../reading.mjs`); with `replay_page_drop`,
/// the seed its check refuses, it drops the last press.
#[cfg(any(replay_page = "history", replay_page = "rolling"))]
pub fn under() -> Option<Vec<u8>> {
    let mut sim = Sim::new::<LanternField>(Args::default(), 7, IDENTITY).ok()?;
    #[cfg(replay_page = "history")]
    let mut tape = exact_game_replay::History::start(&mut sim, None).ok()?;
    #[cfg(replay_page = "rolling")]
    let rolling = exact_game_replay::Policy::Rolling { every: 64 };
    #[cfg(replay_page = "rolling")]
    let mut tape = Recorder::under(&sim, rolling).ok()?;
    for t in 0..120 {
        for (_, press, action) in SCRIPT.iter().filter(|s| s.0 == t) {
            if cfg!(replay_page_drop) && t == SCRIPT[4].0 {
                continue;
            }
            let kind = match press {
                true => InputKind::Pressed((*action).into()),
                false => InputKind::Released((*action).into()),
            };
            let (at, player) = (Tick(t), Player(0));
            tape.input(&mut sim, InputEvent { at, player, kind }).ok()?;
        }
        tape.before(&mut sim).ok()?;
        sim.step(1);
        #[cfg(replay_page = "history")]
        tape.after(&mut sim).ok()?;
        #[cfg(replay_page = "rolling")]
        tape.observe(&sim).ok()?;
    }
    #[cfg(replay_page = "history")]
    return Some(tape.capsule().ok()?.encode());
    #[cfg(replay_page = "rolling")]
    Some(tape.finish().ok()?.encode())
}
