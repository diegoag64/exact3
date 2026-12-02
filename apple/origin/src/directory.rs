//! The writer prepares Application Support before NativeDirectory opens its partition.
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
        let parent = path.parent().expect("an absolute store path has a parent");
        std::fs::create_dir_all(parent).map_err(|error| {
            if error.kind() == std::io::ErrorKind::PermissionDenied {
                Refusal::AccessDenied(error.to_string())
            } else {
                Refusal::HostFailure(error.to_string())
            }
        })?;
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
