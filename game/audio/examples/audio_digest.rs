//! Prints the digest of the fixed command stream's two seconds, rendered here.

#[path = "../tests/common/stream.rs"]
mod stream;

fn main() {
    println!("{:#018x}", stream::digest());
}
