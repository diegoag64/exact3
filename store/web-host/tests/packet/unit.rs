use super::*;

#[test]
fn query_packets_borrow_keys_and_reject_trailing_bytes() {
    let keys = [2, 0, 0, 0, 1, 0, 0, 0, 7, 2, 0, 0, 0, 8, 9];
    assert_eq!(Packet::new(&keys).keys().unwrap(), [&[7][..], &[8, 9]]);
    let packet = [1, 1, 0, 0, 0, 7, 0, 3, 0, 0, 0, 9];
    let range = Packet::new(&packet[..11]).range(true).unwrap();
    assert!(range.reverse);
    assert_eq!(range.lo, Bound::Included(&[7][..]));
    assert_eq!(range.hi, Bound::Unbounded);
    assert_eq!(range.limit, 3);
    assert!(Packet::new(&packet).range(false).is_err());
}

#[test]
fn seeded_truncated_edit_cannot_commit_its_prefix() {
    let input = [
        2, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 42, 77, 1, 0, 0, 0, 1, 0, 0, 0, 5,
    ];
    assert_eq!(Packet::new(&input).batch(), Err(invalid()));
}

/// The most entries a light commit holds (`INTERFACE.md`): an edit is 8 bytes and its
/// key in the request, and a batch holds a key once, so the smallest are the 256 keys of
/// one byte and then keys of two. 434 of them are a request of 4,088 bytes, the 435th
/// would make it 4,098, and 434 entries are under the 512 that the float's cap holds.
#[test]
fn a_light_request_holds_434_entries_at_the_most() {
    use crate::debt::{LIGHT, SMALL, THIRD};
    let keys = (0..=255u8)
        .map(|byte| vec![byte])
        .chain((0..=255u8).map(|byte| vec![1, byte]));
    let (mut request, mut held) = (vec![0; 4], 0u32);
    for key in keys {
        if request.len() + 8 + key.len() > LIGHT {
            break;
        }
        request.extend((key.len() as u32).to_le_bytes());
        request.extend(u32::MAX.to_le_bytes());
        request.extend(key);
        held += 1;
    }
    request[..4].copy_from_slice(&held.to_le_bytes());
    let batch = Packet::new(&request).batch().unwrap();
    assert_eq!((batch.entries().count(), request.len()), (434, 4_088));
    const { assert!(434 * 128 <= THIRD / SMALL) };
}
