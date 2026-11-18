use std::io::{Cursor, ErrorKind};

#[test]
fn refuses_an_oversized_reply_without_reading_it_into_memory() {
    let limit = 16 * 1024 * 1024;
    let mut oversized = vec![b' '; limit - 4];
    oversized.extend_from_slice(b"true\n");
    let mut from = Cursor::new(&oversized);
    let refused = exact_session_api::receive::<bool>(&mut from).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::InvalidData);
    assert!(refused.to_string().contains("reply exceeds"));
    assert_eq!(from.position(), 0, "the oversized slice was copied");

    let mut exact = vec![b' '; limit - 5];
    exact.extend_from_slice(b"true\nfalse\n");
    let mut from = Cursor::new(&exact);
    assert_eq!(
        exact_session_api::receive::<bool>(&mut from).unwrap(),
        Some(true)
    );
    assert_eq!(
        exact_session_api::receive::<bool>(&mut from).unwrap(),
        Some(false)
    );
}
