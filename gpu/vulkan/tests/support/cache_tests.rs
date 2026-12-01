//! The saved cache's envelope, on properties written here.
use super::*;

fn device() -> vk::PhysicalDeviceProperties {
    vk::PhysicalDeviceProperties {
        api_version: vk::make_api_version(0, 1, 3, 284),
        driver_version: 7,
        vendor_id: 0x5143,
        device_id: 0x0722_0001,
        pipeline_cache_uuid: [9; 16],
        ..Default::default()
    }
}

/// A driver's cache: its version-one header, then its own bytes.
fn native(p: &vk::PhysicalDeviceProperties) -> Vec<u8> {
    let mut bytes = Vec::new();
    for word in [32u32, 1, p.vendor_id, p.device_id] {
        bytes.extend(word.to_le_bytes());
    }
    bytes.extend(p.pipeline_cache_uuid);
    bytes.extend(b"compiled pipelines");
    bytes
}

/// Seals bytes again after a change, as a writer on another device or driver would have.
fn resealed(mut saved: Vec<u8>, change: impl FnOnce(&mut [u8])) -> Vec<u8> {
    let record = saved.len() - DIGEST;
    change(&mut saved[..record]);
    let digest = sha256(&saved[..record]);
    saved[record..].copy_from_slice(&digest);
    saved
}

#[test]
fn a_saved_cache_opens_on_its_device_and_driver() {
    let p = device();
    let saved = seal(&native(&p), &p);
    assert_eq!(open(&saved, &p), Ok(&native(&p)[..]));
}

#[test]
fn seeded_changes_to_a_saved_cache_are_refused_by_name() {
    let p = device();
    let saved = seal(&native(&p), &p);
    let refused = |saved: &[u8], on: &vk::PhysicalDeviceProperties, name: &str| {
        let refusal = open(saved, on).unwrap_err();
        assert!(refusal.contains(name), "{refusal}: not {name}");
    };
    // Every byte of the envelope is under the digest.
    for at in 0..saved.len() {
        let mut changed = saved.clone();
        changed[at] ^= 1;
        let name = if at < MAGIC.len() {
            "not an envelope of this version"
        } else {
            "is corrupted"
        };
        refused(&changed, &p, name);
    }
    for length in 0..saved.len() {
        let name = if length < MAGIC.len() + KEY + DIGEST {
            "not an envelope of this version"
        } else {
            "is corrupted"
        };
        refused(&saved[..length], &p, name);
    }
    // Each part of the key: another driver version, API version, device, vendor and identity.
    let another = "saved on another device or driver";
    for other in [
        vk::PhysicalDeviceProperties {
            driver_version: 8,
            ..p
        },
        vk::PhysicalDeviceProperties {
            api_version: vk::make_api_version(0, 1, 3, 285),
            ..p
        },
        vk::PhysicalDeviceProperties { device_id: 1, ..p },
        vk::PhysicalDeviceProperties { vendor_id: 1, ..p },
        vk::PhysicalDeviceProperties {
            pipeline_cache_uuid: [8; 16],
            ..p
        },
    ] {
        refused(&saved, &other, another);
        refused(&seal(&native(&p), &other), &p, another);
    }
    // A driver's header that disagrees with a key that matches: a length under the header's
    // or beyond the bytes, and each field after it.
    let header = "header names another device or driver";
    for (at, bits) in [(0, 32), (0, 128), (4, 2), (8, 2), (12, 2), (16, 2), (31, 2)] {
        let changed = resealed(saved.clone(), |record| {
            record[MAGIC.len() + KEY + at] ^= bits
        });
        refused(&changed, &p, header);
    }
    refused(&seal(&native(&p)[..31], &p), &p, header);
    refused(&seal(&[], &p), &p, header);
}

/// Bytes past the envelope's limit are refused for their length, whatever they hold, and a
/// file past it is refused before it is read.
#[test]
fn seeded_bytes_past_the_limit_are_refused_by_name_before_they_are_read() {
    let p = device();
    let name = "is over the envelope's limit of 67108864 bytes";
    // Untouched pages: a refusal that read them would first have to digest them.
    let mut long = vec![0; PIPELINE_CACHE_LIMIT + 1];
    let refusal = open(&long, &p).unwrap_err();
    assert!(refusal.contains(name), "{refusal}");
    long[..MAGIC.len()].copy_from_slice(MAGIC);
    let refusal = open(&long, &p).unwrap_err();
    assert!(refusal.contains(name), "{refusal}");
    assert_eq!(
        room(PIPELINE_CACHE_LIMIT) + MAGIC.len() + KEY + DIGEST,
        PIPELINE_CACHE_LIMIT
    );
    assert_eq!(room(10), 0);

    let unique = format!(
        "exact-vulkan-cache-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    );
    let path = std::env::temp_dir().join(unique);
    let saved = seal(&native(&p), &p);
    std::fs::write(&path, &saved).unwrap();
    let file = std::fs::File::open(&path).unwrap();
    assert_eq!(read_saved_pipeline_cache(&file), Ok(saved));
    // A sparse file one byte past the limit.
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(PIPELINE_CACHE_LIMIT as u64 + 1).unwrap();
    let refusal = read_saved_pipeline_cache(&std::fs::File::open(&path).unwrap());
    std::fs::remove_file(&path).unwrap();
    let refusal = refusal.unwrap_err();
    assert!(
        refusal.contains("is 67108865 bytes, over the envelope's limit of 67108864 bytes"),
        "{refusal}"
    );
}

/// A file that grows after its length was read. The read stops at the limit, which says
/// nothing of what follows it: the byte past the limit is found on the same handle, and the
/// file is refused by name instead of read as its first bytes.
#[test]
fn seeded_file_that_grows_past_the_limit_while_it_is_read_is_refused_by_name() {
    let grown = b"0123456789";
    // Its length read as nine bytes, the limit, before the tenth was written.
    let refusal = read_within(&grown[..], 9, 9).unwrap_err();
    assert_eq!(
        refusal,
        "grew past the envelope's limit of 9 bytes while it was read"
    );
    // A file of exactly the limit is read whole, and so is one that grew within it.
    assert_eq!(read_within(&grown[..9], 9, 9), Ok(grown[..9].to_vec()));
    assert_eq!(read_within(&grown[..], 4, 10), Ok(grown.to_vec()));
    let long = read_within(&grown[..], 10, 9).unwrap_err();
    assert_eq!(long, "is 10 bytes, over the envelope's limit of 9 bytes");
}
