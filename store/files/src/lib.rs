//! The numbered files of LLP 1172.026.004.000 §1.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{string::String, vec::Vec};

pub type FileNumber = u32;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Refusal {
    NotFound,
    ShortRead,
    NoSpace,
    Host(String),
    /// The system denied access to a numbered file.
    #[cfg(not(target_arch = "wasm32"))]
    AccessDenied(String),
}

pub trait FileLayer {
    fn len(&mut self, file: FileNumber) -> Result<u64, Refusal>;
    fn read(&mut self, file: FileNumber, at: u64, out: &mut [u8]) -> Result<(), Refusal>;
    /// Writes every supplied byte at the offset, extending the file as needed, or refuses.
    /// A refusal may leave bytes behind. Use `flush` to make a successful write durable.
    fn write(&mut self, file: FileNumber, at: u64, bytes: &[u8]) -> Result<(), Refusal>;
    fn truncate(&mut self, file: FileNumber, len: u64) -> Result<(), Refusal>;
    fn flush(&mut self, file: FileNumber) -> Result<(), Refusal>;
}

/// The host opens and removes these files between calls on the store.
pub trait FileRequests {
    fn needed(&self) -> &[FileNumber];
    fn finished(&self) -> &[FileNumber];
}

/// The host supplies this inventory when the store opens.
pub trait FileInventory {
    fn present(&self) -> Vec<FileNumber>;
    /// Whether a present file is one a layout of the host's own names beside the manifest,
    /// which an open never hands back and whose length it does not ask.
    fn kept(&self, _file: FileNumber) -> bool {
        false
    }
}

/// The native host keeps a new file under a staging name until publication.
pub trait NativeNames {
    type Name;
    type Error;
    fn sync_file(&mut self, name: &Self::Name) -> Result<(), Self::Error>;
    fn rename(&mut self, from: &Self::Name, to: &Self::Name) -> Result<(), Self::Error>;
    fn sync_parent(&mut self, name: &Self::Name) -> Result<(), Self::Error>;
    fn unlink(&mut self, name: &Self::Name) -> Result<(), Self::Error>;
}

/// Publish complete staging bytes before a root or selector may refer to them.
pub fn publish_name<H: NativeNames>(
    host: &mut H,
    from: &H::Name,
    to: &H::Name,
) -> Result<(), H::Error> {
    host.sync_file(from)?;
    host.rename(from, to)?;
    host.sync_parent(to)
}

pub fn retire_name<H: NativeNames>(host: &mut H, name: &H::Name) -> Result<(), H::Error> {
    host.unlink(name)?;
    host.sync_parent(name)
}
