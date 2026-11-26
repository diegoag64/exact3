#![cfg(unix)]

include!("../acceptance.rs");

#[path = "suite.rs"]
mod real;

#[test]
fn real_file_acceptance() {
    real::acceptance();
}

#[test]
fn real_file_work_laws() {
    real::work();
}
