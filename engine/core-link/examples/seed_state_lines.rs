//! The state product with an unused whole-line hash retained in the link.
#[path = "../tests/fixtures/products/run.rs"]
mod run;
fn main() {
    std::hint::black_box(exact_layout::LinesHash::of as fn(&[_]) -> _);
    run::product!(include!("../tests/fixtures/body.expr"));
}
