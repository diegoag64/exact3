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
}
