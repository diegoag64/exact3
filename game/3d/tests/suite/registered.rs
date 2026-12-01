//! Both suites check registration against their own package and running program.
#[path = "../../../render-core/tests/suite/registered.rs"]
mod registration;

pub use registration::check;
