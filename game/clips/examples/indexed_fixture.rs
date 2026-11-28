//! Emits the indexed example's text fixture from the generated acceptance input.
#[path = "../tests/common/indexed.rs"]
mod fixture;
fn main() {
    let bytes = fixture::small_record();
    for row in bytes.chunks(32) {
        for b in row {
            print!("{b:02x}");
        }
        println!();
    }
}
