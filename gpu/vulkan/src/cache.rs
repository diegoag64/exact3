//! The saved pipeline cache (LLP 1187 D3): an envelope around the driver's bytes, which is
//! checked against the device and driver before the driver is given them.
use ash::vk;
use exact_gpu_manifest::sha256;

/// The envelope's version.
const MAGIC: &[u8; 8] = b"EXVKPC01";
const KEY: usize = 32;
const DIGEST: usize = 32;

/// The most bytes a saved pipeline cache's envelope holds, whole. A longer cache is not
/// saved, and longer bytes are refused before any of them is read.
pub const PIPELINE_CACHE_LIMIT: usize = 64 << 20;

/// The driver's bytes an envelope of at most `limit` bytes has room for.
pub(super) fn room(limit: usize) -> usize {
    limit.saturating_sub(MAGIC.len() + KEY + DIGEST)
}

/// The refusal to save a driver's cache of `native` bytes.
pub(super) fn too_long_to_save(native: usize, limit: usize) -> String {
    format!(
        "Vulkan pipeline cache of {native} driver bytes is over the envelope's limit of {limit} bytes; fix: keep the cache saved before, or open the device without one to begin a smaller cache"
    )
}

/// Why a device began with an empty cache though the envelope admitted the saved bytes.
pub(super) fn refused_by_driver(result: vk::Result) -> String {
    format!(
        "Vulkan pipeline cache was refused by the driver ({result:?}); fix: save the cache again on this device"
    )
}

/// Reads a saved envelope from a file its caller opened, for
/// [`crate::VulkanDevice::with_trusted_pipeline_cache`]: the caller who vouches for the bytes
/// chooses the file and how it is opened. A file longer than [`PIPELINE_CACHE_LIMIT`] is
/// refused by name, before any of it is read where its length already says so.
pub fn read_saved_pipeline_cache(file: &std::fs::File) -> Result<Vec<u8>, String> {
    let refuse = |what: String| {
        format!("Vulkan pipeline cache file {what}; fix: save the cache again on this device")
    };
    let length = file.metadata().map_err(|e| refuse(unread(e)))?.len();
    read_within(file, length, PIPELINE_CACHE_LIMIT as u64).map_err(refuse)
}

fn unread(e: std::io::Error) -> String {
    format!("was not read ({e})")
}

/// The bytes of a file whose length read as `length`: at most `limit` of them, or what
/// refuses the file.
fn read_within(mut file: impl std::io::Read, length: u64, limit: u64) -> Result<Vec<u8>, String> {
    if length > limit {
        return Err(format!(
            "is {length} bytes, over the envelope's limit of {limit} bytes"
        ));
    }
    use std::io::Read as _;
    // The file may grow after its length was read: no more than the limit is taken.
    let mut bytes = Vec::with_capacity(length as usize);
    let taken = file.by_ref().take(limit).read_to_end(&mut bytes);
    taken.map_err(unread)?;
    // A read that stops at the limit says nothing of what follows it, so the same handle is
    // asked for one byte more: a file that has one is over the limit.
    if bytes.len() as u64 == limit {
        match file.read_exact(&mut [0]) {
            Ok(()) => {
                return Err(format!(
                    "grew past the envelope's limit of {limit} bytes while it was read"
                ));
            }
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {}
            Err(e) => return Err(unread(e)),
        }
    }
    Ok(bytes)
}

/// What became of the saved pipeline cache when the device opened, and what the driver has
/// said of each pipeline it created since.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PipelineCacheReport {
    /// Whether the saved bytes passed every check and began the device's cache.
    pub loaded: bool,
    /// Why saved bytes were ignored. The device then began with an empty cache.
    pub refusal: Option<String>,
    /// Pipelines created.
    pub created: u64,
    /// Those whose creation the driver reported on. It reports from Vulkan 1.3, and below it
    /// where the device offers `VK_EXT_pipeline_creation_feedback`.
    pub reported: u64,
    /// Those whose own record says the cache served the pipeline. These alone make a launch
    /// warm.
    pub hits: u64,
    /// Those every stage of which it reported as served from the cache, whatever it said of
    /// the pipeline: a diagnostic beside `hits`.
    pub stage_hits: u64,
}

impl PipelineCacheReport {
    /// LLP 1187 §3's warm launch: the saved cache loaded, and the driver reported every
    /// pipeline created since as served from it whole.
    pub fn warm(&self) -> bool {
        self.loaded && self.created > 0 && self.hits == self.created
    }
}

/// The device and driver a cache serves: the vendor, device, driver version and API version,
/// and the identity the driver gives its caches.
fn key(p: &vk::PhysicalDeviceProperties) -> [u8; KEY] {
    let mut key = [0; KEY];
    let words = [p.vendor_id, p.device_id, p.driver_version, p.api_version];
    for (i, word) in words.into_iter().enumerate() {
        key[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
    key[16..].copy_from_slice(&p.pipeline_cache_uuid);
    key
}

/// The magic, the key, the driver's bytes, and a SHA-256 digest of all of them. The digest
/// finds corruption and mismatched parts, not a cache rewritten on purpose.
pub(super) fn seal(native: &[u8], p: &vk::PhysicalDeviceProperties) -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    bytes.extend(key(p));
    bytes.extend(native);
    bytes.extend(sha256(&bytes));
    bytes
}

/// The driver's bytes inside a saved cache, or the name of what refuses it.
pub(super) fn open<'a>(
    saved: &'a [u8],
    p: &vk::PhysicalDeviceProperties,
) -> Result<&'a [u8], String> {
    let refuse = |what: &str| {
        Err(format!(
            "Vulkan pipeline cache {what}; fix: save the cache again on this device"
        ))
    };
    if saved.len() > PIPELINE_CACHE_LIMIT {
        return refuse(&format!(
            "is over the envelope's limit of {PIPELINE_CACHE_LIMIT} bytes"
        ));
    }
    if saved.len() < MAGIC.len() + KEY + DIGEST || !saved.starts_with(MAGIC) {
        return refuse("is not an envelope of this version");
    }
    let (record, digest) = saved.split_at(saved.len() - DIGEST);
    if digest != sha256(record) {
        return refuse("is corrupted");
    }
    let (saved_key, native) = record[MAGIC.len()..].split_at(KEY);
    if saved_key != key(p) {
        return refuse("was saved on another device or driver");
    }
    // The driver's header, version one: its length, the version, the vendor, the device and
    // the cache identity.
    let word = |i: usize| {
        let bytes = native.get(i * 4..i * 4 + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().unwrap()))
    };
    let whole = word(0).is_some_and(|length| length >= 32 && length as usize <= native.len());
    if !(whole
        && word(1) == Some(1)
        && word(2) == Some(p.vendor_id)
        && word(3) == Some(p.device_id)
        && native.get(16..32) == Some(&p.pipeline_cache_uuid[..]))
    {
        return refuse("header names another device or driver");
    }
    Ok(native)
}

#[cfg(test)]
#[path = "../tests/support/cache_tests.rs"]
mod tests;
