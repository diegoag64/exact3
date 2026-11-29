//! Prints the rollback and save table natively; `wharf_hashes_wasm` exports it for wasm32.
#[path = "../tests/hashes/mod.rs"]
mod hashes;

fn main() {
    for hash in hashes::table() {
        println!("{hash:#018x}");
    }
}
