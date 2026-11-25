//! The malformed capsules' codes and the kept capsule's replay, as a wasm32 module Bun loads
//! (`scripts/wasm.mjs`). Natively, `tests/malformed.rs` and the crate's tests read the same.
#[path = "../tests/malformed/cases.rs"]
mod cases;
#[path = "../tests/legacy/game.rs"]
mod legacy;

use exact_game_core::{Identity, Tick};
use exact_game_replay::{Capsule, Replay};

fn number(code: &str) -> u32 {
    code[1..].parse().unwrap_or(u32::MAX)
}

/// How many malformed capsules there are.
#[no_mangle]
pub extern "C" fn replay_cases() -> u32 {
    cases::cases().len() as u32
}

/// The code that should refuse case `i`, as a number (`E0917` is 917).
#[no_mangle]
pub extern "C" fn replay_case_expected(i: u32) -> u32 {
    number(cases::cases()[i as usize].code)
}

/// Whether case `i` is text, which reads events by the names a delivery build does not carry.
#[no_mangle]
pub extern "C" fn replay_case_text(i: u32) -> u32 {
    u32::from(cases::cases()[i as usize].text)
}

/// The code that refuses case `i`, as a number; zero where it is admitted.
#[no_mangle]
pub extern "C" fn replay_case(i: u32) -> u32 {
    cases::outcome(&cases::cases()[i as usize]).map_or(0, number)
}

/// The kept capsule, written before inputs carried fingerprints, played to its end: its
/// world's hash, which each boundary's recorded hash has been checked against; zero where
/// it is refused (`replay_legacy_code`), or where its text form does not read back to its
/// bytes (a build without names, a delivery, must refuse the text form with E0938 instead).
#[no_mangle]
pub extern "C" fn replay_legacy() -> u64 {
    legacy().ok().flatten().unwrap_or(0)
}

/// The code that refuses the kept capsule, as a number; zero where it opens. A delivery,
/// which holds no names to compare a capsule without fingerprints by, refuses it (E0510).
#[no_mangle]
pub extern "C" fn replay_legacy_code() -> u32 {
    legacy().err().map_or(0, |e| number(e.code()))
}

/// Whether this build holds declared names: zero in a delivery.
#[no_mangle]
pub extern "C" fn replay_names() -> u32 {
    u32::from(!exact_game_core::data::shown("names").is_empty())
}

fn legacy() -> Result<Option<u64>, exact_game_replay::Error> {
    let bytes = cases::unhex(include_str!("../tests/fixtures/legacy-input.capsule.hex"));
    Capsule::decode(&bytes).and_then(|capsule| {
        let text = match exact_game_core::data::shown("names") {
            "" => capsule.to_text().err().map(|e| e.code()) == Some("E0938"),
            _ => Capsule::from_text(&capsule.to_text()?)?.encode() == bytes,
        };
        let mut replay = Replay::open::<legacy::Legacy>(&capsule, Identity::default())?;
        replay.step_to(capsule.end_tick())?;
        Ok((text && capsule.end_tick() == Tick(3)).then(|| replay.sim().hash()))
    })
}

/// A recording carried across the byte limit by boundaries (0), frames (1) or saved
/// checkpoints (2), refused there with E0957: the last tick it accepted, whose capsule
/// decodes and replays (`cases::across_limit`); -1 where any of that fails.
#[no_mangle]
pub extern "C" fn replay_limit(i: u32) -> i64 {
    let all = [
        cases::Growth::Boundaries,
        cases::Growth::Frames,
        cases::Growth::Saves,
    ];
    match cases::across_limit(all[i as usize], false) {
        Ok(("E0957", end)) => end as i64,
        _ => -1,
    }
}

/// The code that refuses a recording whose starting save is over the byte limit, as a
/// number; zero where it starts.
#[no_mangle]
pub extern "C" fn replay_start_limit() -> u32 {
    cases::over_limit_start().map_or(0, number)
}
