#[cfg(not(target_arch = "wasm32"))]
mod common;
#[cfg(not(target_arch = "wasm32"))]
#[path = "../../fixtures/lantern-field/examples/field/mod.rs"]
mod field;
#[cfg(not(target_arch = "wasm32"))]
mod probe;

#[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
#[path = "../../render-core/tests/suite/registered.rs"]
mod registered;

#[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
#[test]
fn every_test_file_is_registered() {
    registered::check();
}

#[path = "bundle.rs"]
mod bundle;
#[path = "content_ceiling.rs"]
mod content_ceiling;
#[path = "convert.rs"]
mod convert;
#[path = "cost.rs"]
mod cost;
#[path = "current.rs"]
mod current;
#[path = "holes.rs"]
mod holes;
#[path = "hostile.rs"]
mod hostile;
#[path = "lantern.rs"]
mod lantern;
#[path = "lifecycle.rs"]
mod lifecycle;
#[path = "look_boundary.rs"]
mod look_boundary;
#[path = "resolve.rs"]
mod resolve;
#[path = "spawn.rs"]
mod spawn;
#[path = "spawn_cost.rs"]
mod spawn_cost;
#[path = "tables.rs"]
mod tables;
