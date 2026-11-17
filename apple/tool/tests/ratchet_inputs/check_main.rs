#[path = "catalogue.rs"]
mod catalogue;
#[path = "check.rs"]
mod input_check;
fn main() {
    catalogue::check();
    input_check::check();
}
