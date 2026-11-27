use super::*;

fn page(sum: u32) -> Rc<Decoded> {
    let mut bytes = [0; PAGE];
    bytes[2..4].copy_from_slice(&48u16.to_le_bytes());
    for row in 0..48 {
        let start = 60 + row * 82;
        let key = row as u8;
        bytes[start..start + 6].copy_from_slice(&[1, 0, key, 1, 0, key]);
    }
    Rc::new(Decoded::written(&bytes, sum).unwrap())
}

#[test]
fn table_cache_bounds_decoded_bytes_and_replaces_a_written_address() {
    let mut cache = PageCache::default();
    let check = |cache: &PageCache| {
        (cache.bytes() <= TABLE_BYTES)
            .then_some(())
            .ok_or("held table pages exceed the byte bound")
    };
    for file in 1..=TABLE_SLOTS as u32 {
        cache.insert((file, 0), page(file));
        check(&cache).unwrap();
    }
    let last = TABLE_SLOTS as u32;
    let at = |file, checksum| Ref {
        file,
        offset: 0,
        checksum,
    };
    assert!(cache.get(at(1, 1)).unwrap().is_none());
    assert!(cache.get(at(last, last)).unwrap().is_some());
    cache.insert((last, 0), page(last + 1));
    assert!(cache.get(at(last, last)).is_err());
    assert!(cache.get(at(last, last + 1)).unwrap().is_some());

    let mut unbounded = PageCache::default();
    for file in 1..=last {
        let decoded = page(file);
        unbounded.decoded += decoded.bytes();
        unbounded.entries.push(((file, 0), decoded));
    }
    assert_eq!(
        check(&unbounded),
        Err("held table pages exceed the byte bound")
    );
}
