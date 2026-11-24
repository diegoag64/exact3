//! Lantern Field's bundle digest and its resolved form's, and the hash of the
//! world spawned from its scene after `ticks`, for a host that loads this as a
//! module.

#[path = "digest/mod.rs"]
mod digest;
#[path = "../../fixtures/lantern-field/examples/field/mod.rs"]
mod field;

#[no_mangle]
pub extern "C" fn scene_bundle_digest() -> u64 {
    digest::digests().0
}

#[no_mangle]
pub extern "C" fn scene_resolved_digest() -> u64 {
    digest::digests().1
}

#[no_mangle]
pub extern "C" fn scene_spawned_hash(ticks: u32) -> u64 {
    let (mut sim, _) = field::start::<field::FromScene>(Default::default(), 11);
    sim.step(ticks as u64);
    sim.hash()
}

/// One when the scene of a bundle with a `Key` row is refused with E0715.
#[no_mangle]
pub extern "C" fn scene_keyed_refused() -> u32 {
    (digest::keyed_spawn() == "E0715") as u32
}
