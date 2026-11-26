use exact_runner as runner_crate;

#[path = "../../../runner/src/runner/modules/retirement_tests.rs"]
mod held_data;

fn main() {
    held_data::run();
}
