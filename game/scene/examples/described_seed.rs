//! A seed for the delivery check (`game/web/tests/descriptive.test.mjs`): an
//! optimized wasm that keeps what a tool is told of a type as data, read
//! through a pointer, and holds no function of the description.

use exact_game_core::data::About;
use exact_game_core::Data;

/// A record with no fields, so what it is told points at no other type's.
#[derive(Clone, Copy, Data)]
pub struct Told {}

#[no_mangle]
pub extern "C" fn told() -> usize {
    match Told::about() {
        About::Record(name, f) => name.as_ptr() as usize ^ f.marked.as_ptr() as usize,
        _ => 0,
    }
}
