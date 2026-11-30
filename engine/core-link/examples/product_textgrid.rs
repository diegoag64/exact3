//! The release product of `tests/fixtures/products/textgrid.contract`, linked with its emitted links.
#[path = "../tests/fixtures/products/run.rs"]
mod run;
fn main() {
    run::product!(include!("../tests/fixtures/products/textgrid.expr"));
}
