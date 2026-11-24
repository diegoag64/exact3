#![forbid(unsafe_code)]
#[path = "../tests/common/mod.rs"]
mod common;
fn main() {
    let hash = common::digest();
    #[cfg(not(target_arch = "wasm32"))]
    println!("{hash:#018x}");
    #[cfg(target_arch = "wasm32")]
    assert_eq!(hash, common::PIN);
}
