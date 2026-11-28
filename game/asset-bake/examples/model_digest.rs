//! Prints the model bake, reader and sampled palette digest.
#[path = "../tests/models/mod.rs"]
mod models;
#[path = "../tests/models/skin.rs"]
mod skin;
fn main() {
    println!("{:016x}", skin::model_digest());
}
