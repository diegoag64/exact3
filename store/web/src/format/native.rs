use core::arch::aarch64::{__crc32cb, __crc32cd};

#[target_feature(enable = "crc")]
fn update(mut sum: u32, bytes: &[u8]) -> u32 {
    let mut words = bytes.chunks_exact(8);
    for word in &mut words {
        sum = __crc32cd(sum, u64::from_le_bytes(word.try_into().unwrap()));
    }
    for &byte in words.remainder() {
        sum = __crc32cb(sum, byte);
    }
    sum
}

#[allow(unsafe_code)]
pub(super) fn crc32c(sum: u32, bytes: &[u8]) -> u32 {
    // This module is compiled only for targets that require the CRC extension.
    unsafe { update(sum, bytes) }
}
