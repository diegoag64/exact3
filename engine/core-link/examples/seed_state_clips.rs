//! A seeded product: the state plan's emitted links with the scroll view's clip
//! lowering added, which its plan does not use. The link-map check must refuse it.
#[path = "../tests/fixtures/products/run.rs"]
mod run;
fn main() {
    run::product!(exact_core_plan::Links {
        clips: Some(exact_core_plan::CLIPS),
        ..include!("../tests/fixtures/body.expr")
    });
}
