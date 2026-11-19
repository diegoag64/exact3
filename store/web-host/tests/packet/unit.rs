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
