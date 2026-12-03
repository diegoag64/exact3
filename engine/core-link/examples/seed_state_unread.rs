//! A seeded product: the state plan's emitted links with a row of the admission table
//! with no unit selected, which its plan does not declare. The link-map check must
//! refuse it.
#[path = "../tests/fixtures/products/run.rs"]
mod run;
const STATE: exact_core_plan::Links = include!("../tests/fixtures/body.expr");
fn main() {
    run::product!(exact_core_plan::Links {
        property_mask: STATE.property_mask | exact_core_plan::UNREAD_ROWS,
        ..STATE
    });
}
