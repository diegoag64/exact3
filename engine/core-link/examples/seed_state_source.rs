#[path = "../tests/fixtures/products/run.rs"]
mod run;
fn main() {
    run::product!(exact_core_plan::Links {
        data: Some(exact_core_plan::SOURCES),
        ..include!("../tests/fixtures/body.expr")
    });
}
