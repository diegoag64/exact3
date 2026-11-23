//! A host receives rendering refusals without formatting their float arguments.
use exact_game_render_core::refusal::{Argument, Refusal};

#[test]
fn typed_receipt_is_a_code_followed_by_exact_tagged_arguments() {
    let nested = Refusal {
        code: "E0151",
        arguments: vec![Argument::Unsigned(99), Argument::Unsigned(5)],
    };
    let refusal = Refusal {
        code: "E0200",
        arguments: vec![
            Argument::Unsigned(u64::MAX),
            Argument::Float(0.1f32.to_bits()),
            Argument::Text("λ"),
            Argument::Owned("ok".into()),
            Argument::Signed(-7),
            Argument::Nested(Box::new(nested)),
            Argument::Formats(vec![1, 3]),
        ],
    };
    let mut bytes = Vec::new();
    refusal
        .write::<()>(|chunk| {
            bytes.extend_from_slice(chunk);
            Ok(())
        })
        .unwrap();
    let mut expected = b"\0E0200\x01".to_vec();
    expected.extend_from_slice(&u64::MAX.to_le_bytes());
    expected.push(2);
    expected.extend_from_slice(&0.1f32.to_bits().to_le_bytes());
    expected.extend_from_slice(b"\x03\x02\0\0\0\xce\xbb");
    expected.extend_from_slice(b"\x03\x02\0\0\0ok");
    expected.push(4);
    expected.extend_from_slice(&(-7i64).to_le_bytes());
    expected.extend_from_slice(b"\x05E0151\x01");
    expected.extend_from_slice(&99u64.to_le_bytes());
    expected.push(1);
    expected.extend_from_slice(&5u64.to_le_bytes());
    expected.extend_from_slice(b"\x06\x02\0\0\0\x01\x03");
    assert_eq!(bytes, expected);
    let mut remaining = bytes.len() - 1;
    assert_eq!(
        refusal.write(|chunk| {
            remaining = remaining.checked_sub(chunk.len()).ok_or("receipt full")?;
            Ok(())
        }),
        Err("receipt full")
    );
}
