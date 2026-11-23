//! Prints the pinned 600-tick camera digest on the native architecture.

#[path = "../tests/common/script.rs"]
mod script;

fn main() {
    println!("{:#018x}", script::digest_600());
}
