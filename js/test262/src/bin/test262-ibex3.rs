//! Test262 over the vendored `ibex3` VM: `verify`, `run`, `sample` (see `exact_js_test262::cli`).
fn main() {
    exact_js_test262::cli::main_for(&exact_js_test262::ibex3::Ibex3);
}
