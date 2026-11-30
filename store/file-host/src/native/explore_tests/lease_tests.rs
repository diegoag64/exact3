use crate::{disk::with_lease_copy, Directory, NativeDirectory};
use exact_store_api::{Refusal, StoreDirectory};
use std::path::Path;

fn check_lease_release<D: StoreDirectory>(directory: &D, path: &Path) {
    let reopen_after = |release: fn(&D, D::Handle)| {
        // The duplicate keeps the open file description alive, as a child can before exec.
        let (writer, _inherited) = with_lease_copy(|| directory.open(path, 2));
        release(directory, writer.unwrap());
        directory.open(path, 2).map(drop)
    };
    let reopen_after_failed_open = || {
        let (failed, _inherited) = with_lease_copy(|| directory.open(path, 1));
        assert_eq!(
            failed.err(),
            Some(Refusal::Superseded {
                requested: 1,
                recorded: 2,
            })
        );
        directory.open(path, 2).map(drop)
    };
    assert_eq!(
        [
            ("drop", reopen_after(|_, writer| drop(writer))),
            (
                "close",
                reopen_after(|dir, writer| dir.close(writer).unwrap())
            ),
            ("failed open", reopen_after_failed_open()),
        ],
        [("drop", Ok(())), ("close", Ok(())), ("failed open", Ok(()))]
    );
}

#[test]
fn numbered_files_release_lease_with_duplicate() {
    let root = tempfile::tempdir().unwrap();
    let directory = Directory::default();
    directory
        .close(directory.open(root.path(), 2).unwrap())
        .unwrap();
    check_lease_release(&directory, root.path());
}

#[test]
fn native_format_two_releases_lease_with_duplicate() {
    let root = tempfile::tempdir().unwrap();
    let directory = NativeDirectory::new(7, Default::default());
    directory
        .close(directory.create(root.path(), 1, 2).unwrap())
        .unwrap();
    check_lease_release(&directory, root.path());
}
