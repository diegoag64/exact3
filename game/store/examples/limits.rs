//! The store's limit checks, exported for the wasm runner.
#[path = "../tests/common/limits.rs"]
mod limits;
#[path = "../tests/common/public_limits.rs"]
mod public_limits;

#[no_mangle]
pub extern "C" fn hash_limit() {
    public_limits::hash_large_shared_rows();
    limits::hash_large_shared_rows();
}
#[no_mangle]
pub extern "C" fn staging_limit() {
    public_limits::exhausted_staging();
    limits::exhausted_staging();
}
#[no_mangle]
pub extern "C" fn generation_limit() {
    public_limits::terminal_generation();
    limits::terminal_generation();
}
#[cfg(debug_assertions)]
#[no_mangle]
pub extern "C" fn retirement_cost() {
    limits::retirement_cost();
}
fn main() {}
