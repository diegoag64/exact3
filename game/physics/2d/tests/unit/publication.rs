//! The swept trace re-pinned when an impact became a strike (LLP 1188 D7)
//! changed by publication alone: with every swept response published again,
//! as the earlier rule did, it gives the pin it had before the rule. A changed
//! pose, velocity or other saved row would change this digest too.
#[path = "../common/mod.rs"]
mod common;
#[path = "../architecture/swept.rs"]
mod swept;
use exact_game_core::World;

fn every_response(w: &mut World) {
    w.capability_mut::<crate::Physics2D>().state.2.ccd.fault =
        crate::support_tests::SupportFault::EveryResponse;
}

#[test]
#[ignore = "hourly: the pinned trace under the earlier publication"]
fn the_repinned_trace_differs_from_its_earlier_pin_by_publication_alone() {
    let digest = swept::digest_armed(every_response);
    println!("earlier publication: {digest:#018x}");
    assert_eq!(digest, 0x6b178708282b2516);
}
