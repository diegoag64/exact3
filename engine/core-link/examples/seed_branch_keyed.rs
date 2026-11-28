//! A seeded product: the conditional plan's emitted links with the keyed region link,
//! whose kept rows its plan does not use. The link-map check must refuse it.
#[path = "../tests/fixtures/products/run.rs"]
mod run;
fn main() {
    run::product!(exact_core_plan::Links {
        regions: Some(exact_core_plan::KEYED_REGIONS),
        ..include!("../tests/fixtures/products/branch.expr")
    });
}
