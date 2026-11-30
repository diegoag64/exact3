#![cfg(unix)]
extern crate exact_store_file_host as file_host;
extern crate self as exact_store_file_host;
mod partition;
pub use partition::Directory;
#[path = "../../conformance/tests/file_host/mod.rs"]
mod schedules;

#[cfg(feature = "powercut-native")]
#[test]
fn external_recorder_observes_the_strict_barrier() {
    use exact_store_api::{Batch, Durability, Operation, Store};
    use exact_store_faults::NativeOp;

    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("partition");
    let mut dir = file_host::NativeDirectory::new(7, Default::default());
    dir.record_file_operations();
    let mut handle = dir.create(&path, 11, 1).unwrap();
    let open = dir.take_file_operations();
    assert!(open.iter().any(|op| matches!(op, NativeOp::Create(..))));
    let batch = Batch::new([Operation::Put(vec![1], vec![2])]).unwrap();
    handle.commit(&batch, Durability::Relaxed).unwrap();
    let relaxed = dir.take_file_operations();
    assert!(relaxed.iter().any(|op| matches!(op, NativeOp::Write(..))));
    assert!(!relaxed.iter().any(|op| matches!(op, NativeOp::Sync(_))));
    handle.commit(&batch, Durability::Strict).unwrap();
    assert!(dir
        .take_file_operations()
        .iter()
        .any(|op| matches!(op, NativeOp::Sync(_))));
}
