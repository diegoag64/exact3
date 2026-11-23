//! The contact list every tier returns: sorted by pair, a pair's entries kept
//! in the order they happened, alternating, and the same twice in a row refused.

use exact_game_collide::{Contact, Contacts, Phase};
use exact_game_core::Entity;

fn e(index: u32) -> Entity {
    Entity {
        index,
        generation: 0,
    }
}

fn list(by_phase: bool) -> Result<Vec<Contact>, String> {
    let given = vec![
        Contact::new(e(4), e(3), Phase::Ended),
        Contact::new(e(1), e(2), Phase::Began),
        Contact::new(e(3), e(4), Phase::Began),
        Contact::new(e(1), e(2), Phase::Ended),
        Contact::new(e(0), e(9), Phase::Began),
    ];
    let want = vec![
        Contact::new(e(0), e(9), Phase::Began),
        Contact::new(e(1), e(2), Phase::Began),
        Contact::new(e(1), e(2), Phase::Ended),
        Contact::new(e(3), e(4), Phase::Ended),
        Contact::new(e(3), e(4), Phase::Began),
    ];
    let got: Vec<Contact> = Contacts::new_seeded(given, by_phase)
        .iter()
        .copied()
        .collect();
    match got == want {
        true => Ok(got),
        false => Err(format!(
            "the list is {got:?}, not by pair in the order given, {want:?}"
        )),
    }
}

#[test]
fn a_pair_that_began_and_ended_in_one_list_keeps_its_order() {
    list(false).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_list_sorted_by_phase_too_is_refused() {
    super::refused(list(true), "in the order given");
}

#[test]
#[should_panic(expected = "twice in a row")]
fn a_pair_given_the_same_way_twice_in_a_row_is_refused() {
    Contacts::new(vec![
        Contact::new(e(1), e(2), Phase::Began),
        Contact::new(e(2), e(1), Phase::Began),
    ]);
}
