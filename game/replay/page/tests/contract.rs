//! The first game's kept capsule (`../lantern-field.capsule.hex`), recorded natively, is what
//! its session records and replays to its pin; the check page (`../reading.mjs`) replays it
//! in a delivery build, which carries no declared names, to the same hash, and records the
//! session there for `a_capsule_a_delivery_recorded_opens_natively`.
#[path = "../src/script.rs"]
mod script;

use exact_game_core::{data::Printed, InputKind};
use exact_game_lantern_field::{LanternField, IDENTITY};
use exact_game_replay::{Capsule, Replay};

/// The world's hash at the kept capsule's end.
const END: u64 = 0x4b80_f378_51f1_ae71;

fn kept() -> Vec<u8> {
    let text = include_str!("../lantern-field.capsule.hex");
    let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
    let byte = |pair: &[u8]| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
    digits.chunks(2).map(byte).collect()
}

/// A capsule's bytes opened and played to their end: the world's hash.
fn played(bytes: &[u8]) -> Result<u64, String> {
    let capsule = Capsule::decode(bytes).map_err(|e| e.to_string())?;
    let mut replay = Replay::open::<LanternField>(&capsule, IDENTITY).map_err(|e| e.to_string())?;
    replay
        .step_to(capsule.end_tick())
        .map_err(|e| e.to_string())?;
    Ok(replay.sim().hash())
}

#[test]
fn the_kept_capsule_is_what_its_session_records_and_replays_to_its_pin() {
    assert_eq!(script::record(), Some(kept()));
    assert_eq!(played(&kept()), Ok(END));
}

/// Run by `reading.mjs`, which writes the capsule the check page recorded in a delivery
/// build to the file `REPLAY_DELIVERY_CAPSULE` names: it differs from the kept capsule in
/// its input shapes' names alone, holds every input's fingerprint, which a delivery keeps
/// without the names, and replays natively to the same hash.
#[test]
#[ignore = "reading.mjs runs it with a capsule a delivery recorded"]
fn a_capsule_a_delivery_recorded_opens_natively() {
    let path = std::env::var("REPLAY_DELIVERY_CAPSULE").expect("the capsule's path");
    let bytes = std::fs::read(path).unwrap();
    let (recorded, kept) = (
        Capsule::decode(&bytes).unwrap(),
        Capsule::decode(&kept()).unwrap(),
    );
    let mut header = recorded.header().clone();
    assert_ne!(header.input_shapes, kept.header().input_shapes);
    let holds = |print: &u64| {
        let print = print.to_le_bytes();
        header.input_shapes.windows(8).any(|w| w == print)
    };
    assert!(InputKind::PRINTS.iter().all(|(_, print)| holds(print)));
    header.input_shapes.clone_from(&kept.header().input_shapes);
    assert_eq!(
        (&header, recorded.records()),
        (kept.header(), kept.records())
    );
    assert_eq!(played(&bytes), Ok(END));
}
