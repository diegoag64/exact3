//! Prints the digests of the fixed command stream's two seconds, rendered here: as
//! its sounds are, and through their filters and distance models.

#[path = "../tests/common/stream.rs"]
mod stream;

fn main() {
    println!(
        "{:#018x} {:#018x}",
        stream::digest(),
        stream::heard_digest()
    );
}
