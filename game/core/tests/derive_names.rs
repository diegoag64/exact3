//! `#[derive(Data)]` declares nothing a game's own items can collide with: a type
//! beside a game's `SLOTS`, `ID`, `ALTS`, `ABOUT` and `checks`, whose fields name
//! them, derives and round-trips.

use exact_game_core::*;

const SLOTS: usize = 6;
const ID: usize = 2;
const ALTS: usize = 3;
const ABOUT: usize = 1;

#[allow(dead_code)]
fn checks() {}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Plant {
    pub fruit: [Option<u32>; SLOTS],
    pub marks: [u8; ID],
    pub about: [u8; ABOUT],
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub enum Gesture {
    Still,
    Picked { from: [u8; ALTS] },
}

#[test]
fn a_type_beside_items_of_the_derives_names_round_trips() {
    let plant = Plant {
        fruit: [Some(1), None, Some(3), None, None, Some(6)],
        marks: [4, 5],
        about: [7],
    };
    assert_eq!(data::decode::<Plant>(&data::encode(&plant)), Ok(plant));
    let picked = Gesture::Picked { from: [1, 2, 3] };
    assert_eq!(data::decode::<Gesture>(&data::encode(&picked)), Ok(picked));
    assert_ne!(Gesture::Still, picked);
    checks();
}
