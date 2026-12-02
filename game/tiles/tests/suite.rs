#![forbid(unsafe_code)]
mod common;
#[cfg(not(target_arch = "wasm32"))]
#[path = "../../2d/tests/common/mod.rs"]
mod host;

#[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
#[path = "../../render-core/tests/suite/registered.rs"]
mod registered;

#[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
#[test]
fn every_test_file_is_registered() {
    registered::check();
}

#[path = "character.rs"]
mod character;
#[path = "comparison_tick.rs"]
mod comparison_tick;
#[path = "cutout.rs"]
mod cutout;
#[path = "depth.rs"]
mod depth;
#[path = "drawing.rs"]
mod drawing;
#[path = "far.rs"]
mod far;
#[path = "fixture.rs"]
mod fixture;
#[path = "gpu.rs"]
mod gpu;
#[path = "layer.rs"]
mod layer;
#[path = "picture.rs"]
mod picture;
#[path = "render_lens.rs"]
mod render_lens;
#[path = "review.rs"]
mod review;
#[path = "source.rs"]
mod source;
