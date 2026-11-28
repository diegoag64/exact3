#[path = "../tests/fixtures/products/run.rs"]
mod run;
fn main() {
    run::product!(exact_core_plan::Links {
        fetches: Some(exact_core_fetch::FETCHES),
        ..include!("../tests/fixtures/products/source.expr")
    });
}
