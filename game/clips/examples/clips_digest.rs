//! Prints the digest of the table of samples, computed here.

#[path = "../tests/common/table.rs"]
mod table;

fn main() {
    println!("{:#018x}", table::digest());
}
