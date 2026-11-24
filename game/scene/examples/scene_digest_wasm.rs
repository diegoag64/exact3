//! Lantern Field's bundle digest and its resolved form's, for a host that loads
//! this as a module.

#[path = "digest/mod.rs"]
mod digest;

#[no_mangle]
pub extern "C" fn scene_bundle_digest() -> u64 {
    digest::digests().0
}

#[no_mangle]
pub extern "C" fn scene_resolved_digest() -> u64 {
    digest::digests().1
}
