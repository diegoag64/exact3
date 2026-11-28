//! The release product of `tests/fixtures/colour.contract`, linked with its emitted links.
#[path = "../tests/fixtures/products/run.rs"]
mod run;
fn main() {
    run::run(include!("../tests/fixtures/products/colour.expr"));
}
