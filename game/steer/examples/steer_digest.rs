//! Prints the pinned 600-tick steering digest natively (or on x86-64).

#[path = "../tests/common/script.rs"]
#[allow(dead_code)]
mod script;

fn main() {
    println!("{:#018x}", script::digest_600());
}
