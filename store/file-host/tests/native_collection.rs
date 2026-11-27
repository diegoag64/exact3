#![cfg(unix)]
extern crate exact_store_file_host as file_host;
extern crate self as exact_store_file_host;
mod partition;
pub use file_host::Handle;
pub use partition::Directory;
include!("../../collection/tests/acceptance.rs");
#[cfg(feature = "observe")]
#[path = "../../collection/tests/file_host/mark_maintenance.rs"]
mod mark_maintenance;
#[path = "../../collection/tests/file_host/suite.rs"]
mod suite;
#[test]
fn native_collection_acceptance() {
    suite::acceptance();
}
#[test]
fn native_collection_work() {
    suite::work();
}
