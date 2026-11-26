#[path = "../tests/common/mod.rs"]
mod common;
#[no_mangle]
pub extern "C" fn fx_digest() -> u64 {
    common::digest()
}
#[no_mangle]
pub extern "C" fn fx_frame(count: u32) -> u64 {
    common::frame(count)
}
