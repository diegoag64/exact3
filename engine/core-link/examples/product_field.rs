//! The release product of `tests/fixtures/products/field.contract`, linked with its emitted links.
#[path = "../tests/fixtures/products/run.rs"]
mod run;
fn main() {
    run::run(include!("../tests/fixtures/products/field.expr"));
}
