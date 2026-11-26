#[path = "catalogue.rs"]
mod catalogue;
#[path = "check.rs"]
mod input_check;
#[path = "../../../../tools/browser/cargo.rs"]
mod tools;
fn main() {
    catalogue::check();
    input_check::check();
}
