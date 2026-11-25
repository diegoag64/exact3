//! A check page, built only to read what replay costs a page (`reading.mjs`): the first
//! game's page, whose exports this module links, and two calls more. No page ships it.
#![forbid(unsafe_code)]
use exact_game_lantern_field::LanternField;
use exact_game_replay::{Capsule, Replay};
use exact_game_web::{Session, WebGame};

mod script;

exact_game_web::calls! {
    replay(s) -> u64 = replay_bytes(s);
    record(s) -> u32 = record_bytes(s);
}

// Built only for the readings of what a history and a rolling recorder add (`reading.mjs`).
#[cfg(any(replay_page = "history", replay_page = "rolling"))]
exact_game_web::calls! {
    under(s) -> u32 = match script::under() {
        Some(bytes) => {
            s.output = bytes;
            0
        }
        None => 1,
    };
}

/// Plays the capsule in the session's bytes, binary or text, from its start to its end and
/// returns the world's hash; a refusal's receipt (its code and arguments) is written to the
/// session's output, and the call returns zero. A delivery refuses the text form.
fn replay_bytes(s: &mut Session) -> u64 {
    let read = match s.bytes.starts_with(b"exact3-capsule-4") {
        true => std::str::from_utf8(&s.bytes)
            .map_or_else(|_| Capsule::decode(&s.bytes), Capsule::from_text),
        false => Capsule::decode(&s.bytes),
    };
    let played = read.and_then(|capsule| {
        let mut replay = Replay::open::<LanternField>(&capsule, LanternField::identity())?;
        replay.step_to(capsule.end_tick())?;
        Ok(replay.sim().hash())
    });
    match played {
        Ok(hash) => hash,
        Err(error) => {
            s.output.clear();
            let receipt = error.refusal().write(|bytes| {
                s.output.extend_from_slice(bytes);
                Ok::<(), ()>(())
            });
            receipt.map_or(1, |()| 0)
        }
    }
}

/// Records the kept capsule's session (`script.rs`) into the session's output: zero, or one
/// where anything was refused.
fn record_bytes(s: &mut Session) -> u32 {
    match script::record() {
        Some(bytes) => {
            s.output = bytes;
            0
        }
        None => 1,
    }
}
