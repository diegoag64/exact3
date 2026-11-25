//! The session the kept Lantern Field capsule records (`../lantern-field.capsule.hex`): the
//! check page records it in a delivery build, and its test natively.
use exact_game_core::{InputEvent, InputKind, Player, Sim, Tick};
use exact_game_lantern_field::{Args, LanternField, IDENTITY};
use exact_game_replay::Recorder;

/// Lantern Field from its start, its keeper walking right, then up, then ringing the bell,
/// for 120 ticks with a hash every 8: the capsule's bytes; none where anything is refused.
pub fn record() -> Option<Vec<u8>> {
    let mut sim = Sim::new::<LanternField>(Args::default(), 7, IDENTITY).ok()?;
    let mut recorder = Recorder::start(&sim, 8).ok()?;
    let script = [
        (5, true, "right"),
        (40, false, "right"),
        (45, true, "up"),
        (80, false, "up"),
        (90, true, "ring"),
    ];
    for t in 0..120 {
        for (_, press, action) in script.iter().filter(|s| s.0 == t) {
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
    Some(recorder.finish().encode())
}
