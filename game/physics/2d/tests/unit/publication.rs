//! The swept traces pin the order and contents of every response when the
//! publication seed includes supporting contacts alongside strikes (LLP 1188 D7).
#[path = "../common/mod.rs"]
mod common;
// This program calls the armed form only.
#[allow(dead_code)]
#[path = "../architecture/swept.rs"]
mod swept;
use exact_game_core::World;

fn every_response(w: &mut World) {
    w.capability_mut::<crate::Physics2D>().state.2.ccd.fault =
        crate::support_tests::SupportFault::EveryResponse;
}

#[test]
#[ignore = "hourly: the pinned trace with every response published"]
fn every_swept_response_has_a_distinct_publication_trace() {
    let digest = swept::digest_armed(every_response);
    println!("all responses: {digest:#018x}");
    assert_eq!(digest, 0xd80bdbb37b2b6fd3);
}
