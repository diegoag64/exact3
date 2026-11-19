use super::next_sequence;

#[test]
fn sequence_starts_at_one_and_cannot_wrap() {
    assert_eq!(next_sequence(0).unwrap(), 1);
    assert_eq!(next_sequence(u64::MAX - 1).unwrap(), u64::MAX);
    assert_eq!(
        next_sequence(u64::MAX).unwrap_err().code,
        "toolchain.sequence-exhausted"
    );
}
