//! The native directory, optionally measured at the store boundary.
#[cfg(feature = "startup-probe")]
use crate::probe::MeasuredDirectory as NativeDirectory;
use exact_store_api::{Epoch, Refusal, StoreDirectory};
#[cfg(not(feature = "startup-probe"))]
use exact_store_file_host::NativeDirectory;
use std::path::Path;

pub(super) struct Directory(pub NativeDirectory);

impl StoreDirectory for Directory {
    type Handle = <NativeDirectory as StoreDirectory>::Handle;

    fn open_next(&self, path: &Path) -> Result<(Self::Handle, Epoch), Refusal> {
        self.0.open_next(path)
    }

    fn open(&self, path: &Path, epoch: Epoch) -> Result<Self::Handle, Refusal> {
        self.0.open(path, epoch)
    }

    fn close(&self, handle: Self::Handle) -> Result<(), Refusal> {
        self.0.close(handle)
    }

    fn destroy(&self, path: &Path) -> Result<(), Refusal> {
        self.0.destroy(path)
    }
}

#[cfg(all(test, not(feature = "startup-probe")))]
#[test]
fn the_carrier_leaves_ancestor_publication_to_the_store() {
    let root = tempfile::tempdir().unwrap();
    let support = root.path().join("Application Support");
    let path = support.join("Accounts/Origin");
    let directory = Directory(NativeDirectory::new(1, Default::default()));
    assert!(!support.exists());
    let (handle, _) = directory.open_next(&path).unwrap();
    directory.close(handle).unwrap();
    assert!(path.join("selector").is_file());

    let stage = support.join("account.stage");
    let result = directory.open_next(&stage.join("nested/Origin"));
    assert!(
        matches!(result, Err(Refusal::CannotRecover(reason)) if reason.contains("name ends in .stage"))
    );
    assert!(!stage.exists());
}
