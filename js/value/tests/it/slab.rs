use exact_js_value::slab::{
    decode_rows, encode_rows, encode_rows_into, SlabLayout, SlabView, StringOffsetUnit,
    FLAG_STR_OFFS_UTF16, SLAB_HEADER_BYTES, SLAB_MAGIC,
};
use exact_js_value::Shape;
use exact_plan::Value;
use std::rc::Rc;

fn message_shape() -> Shape {
    Shape::Record(vec![
        ("id".into(), Shape::Number),
        ("channelId".into(), Shape::Number),
        ("authorName".into(), Shape::String),
        ("text".into(), Shape::String),
        ("pinned".into(), Shape::Bool),
        ("editedAt".into(), Shape::Option(Box::new(Shape::Number))),
        ("badge".into(), Shape::Option(Box::new(Shape::String))),
        ("muted".into(), Shape::Option(Box::new(Shape::Bool))),
        ("marker".into(), Shape::Unit),
    ])
}

fn sample_rows() -> Vec<Value> {
    vec![
        Value::record(vec![
            Value::Number(1001.0),
            Value::Number(7.0),
            Value::str("author_1"),
            Value::str("Hello café 🚀 日本語!"),
            Value::Bool(true),
            Value::Option(Some(Rc::new(Value::Number(1_735_689_645_000.0)))),
            Value::Option(Some(Rc::new(Value::str("mod ✅")))),
            Value::Option(Some(Rc::new(Value::Bool(false)))),
            Value::Unit,
        ]),
        Value::record(vec![
            Value::Number(1002.0),
            Value::Number(7.0),
            Value::str("author_2"),
            Value::str("Plain ASCII reply"),
            Value::Bool(false),
            Value::Option(None),
            Value::Option(None),
            Value::Option(None),
            Value::Unit,
        ]),
        Value::record(vec![
            Value::Number(1003.0),
            Value::Number(12.0),
            Value::str(""),
            Value::str("🚀"),
            Value::Bool(true),
            Value::Option(Some(Rc::new(Value::Number(0.0)))),
            Value::Option(Some(Rc::new(Value::str("")))),
            Value::Option(Some(Rc::new(Value::Bool(true)))),
            Value::Unit,
        ]),
    ]
}

#[test]
fn typed_slab_roundtrip_utf8_and_utf16_offsets_with_unicode_and_options() {
    let layout = SlabLayout::compile(&message_shape()).unwrap();
    // 3 f64s (24) + 3 strings (24) + 2 bools (2) + 1 presence byte (1) = 51 -> padded to 56.
    assert_eq!(layout.row_stride(), 56);
    assert_eq!(layout.opt_count(), 3);
    assert_eq!(layout.presence_offset(), 50);
    // Must match host/web-js/typed-slab.test.mjs bit-for-bit (P11).
    assert_eq!(layout.schema_hash(), 0x1517_ec8d);

    let expected_utf8_hex = concat!(
        "314c535400000000030000003800000009000000c80000000f0100008dec1715",
        "0000000000488f400000000000001c400080bca2f24179420000000008000000",
        "080000001b000000230000000700000001000700000000000000000000508f40",
        "0000000000001c4000000000000000002a000000080000003200000011000000",
        "000000000000000000000000000000000000000000588f400000000000002840",
        "0000000000000000430000000000000043000000040000004700000000000000",
        "0101070000000000617574686f725f3148656c6c6f20636166c3a920f09f9a80",
        "20e697a5e69cace8aa9e216d6f6420e29c85617574686f725f32506c61696e20",
        "4153434949207265706c79f09f9a80"
    );
    let expected_utf16_hex = concat!(
        "314c535401000000030000003800000009000000c80000000f0100008dec1715",
        "0000000000488f400000000000001c400080bca2f24179420000000008000000",
        "08000000120000001a0000000500000001000700000000000000000000508f40",
        "0000000000001c4000000000000000001f000000080000002700000011000000",
        "000000000000000000000000000000000000000000588f400000000000002840",
        "0000000000000000380000000000000038000000020000003a00000000000000",
        "0101070000000000617574686f725f3148656c6c6f20636166c3a920f09f9a80",
        "20e697a5e69cace8aa9e216d6f6420e29c85617574686f725f32506c61696e20",
        "4153434949207265706c79f09f9a80"
    );

    let rows = sample_rows();
    for (unit, expected_hex) in [
        (StringOffsetUnit::Utf8Bytes, expected_utf8_hex),
        (StringOffsetUnit::Utf16CodeUnits, expected_utf16_hex),
    ] {
        let bytes = encode_rows(&rows, &layout, unit).unwrap();
        let actual_hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            actual_hex, expected_hex,
            "cross-language wire parity mismatch"
        );
        assert_eq!(
            u32::from_le_bytes(bytes[0..4].try_into().unwrap()),
            SLAB_MAGIC
        );
        let flags = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        assert_eq!(
            flags,
            match unit {
                StringOffsetUnit::Utf8Bytes => 0,
                StringOffsetUnit::Utf16CodeUnits => FLAG_STR_OFFS_UTF16,
            }
        );

        let view = SlabView::open(&bytes, &layout).unwrap();
        assert_eq!(view.len(), 3);
        assert_eq!(view.f64_at(0, 0).unwrap(), Some(1001.0));
        assert_eq!(view.str_at(0, 2).unwrap(), Some("author_1"));
        assert_eq!(view.str_at(0, 3).unwrap(), Some("Hello café 🚀 日本語!"));
        assert_eq!(view.bool_at(0, 4).unwrap(), Some(true));
        assert_eq!(view.f64_at(0, 5).unwrap(), Some(1_735_689_645_000.0));
        assert_eq!(view.str_at(0, 6).unwrap(), Some("mod ✅"));
        assert_eq!(view.bool_at(0, 7).unwrap(), Some(false));
        assert_eq!(view.f64_at(1, 5).unwrap(), None);
        assert_eq!(view.str_at(1, 6).unwrap(), None);
        assert_eq!(view.bool_at(1, 7).unwrap(), None);
        assert_eq!(view.str_at(2, 2).unwrap(), Some(""));
        assert_eq!(view.str_at(2, 3).unwrap(), Some("🚀"));

        let decoded = decode_rows(&bytes, &layout).unwrap();
        assert_eq!(decoded, rows);
    }
}

#[test]
fn typed_slab_empty_and_large_4096_batch_reusing_buffer() {
    let layout = SlabLayout::compile(&message_shape()).unwrap();
    let mut buf = Vec::new();
    encode_rows_into(&[], &layout, StringOffsetUnit::Utf16CodeUnits, &mut buf).unwrap();
    assert_eq!(buf.len(), SLAB_HEADER_BYTES);
    assert_eq!(decode_rows(&buf, &layout).unwrap(), Vec::<Value>::new());

    let mut rows = Vec::with_capacity(4096);
    for i in 0..4096u32 {
        rows.push(Value::record(vec![
            Value::Number(i as f64),
            Value::Number((i % 16) as f64),
            Value::str(&format!("user_{}", i % 100)),
            Value::str(if i % 7 == 0 {
                "emoji 🚀 café"
            } else {
                "plain ascii payload"
            }),
            Value::Bool((i & 1) == 0),
            if i % 3 == 0 {
                Value::Option(Some(Rc::new(Value::Number(i as f64 + 0.5))))
            } else {
                Value::Option(None)
            },
            if i % 5 == 0 {
                Value::Option(Some(Rc::new(Value::str("vip"))))
            } else {
                Value::Option(None)
            },
            Value::Option(Some(Rc::new(Value::Bool((i & 2) != 0)))),
            Value::Unit,
        ]));
    }
    encode_rows_into(&rows, &layout, StringOffsetUnit::Utf16CodeUnits, &mut buf).unwrap();
    assert_eq!(decode_rows(&buf, &layout).unwrap(), rows);
}

#[test]
fn typed_slab_refuses_nested_shapes_and_seeded_corruptions() {
    // Nested shapes refused at compile time.
    let nested = Shape::Record(vec![("tags".into(), Shape::List(Box::new(Shape::String)))]);
    assert!(SlabLayout::compile(&nested).is_err());
    assert!(SlabLayout::compile(&Shape::Number).is_err());

    let layout = SlabLayout::compile(&message_shape()).unwrap();
    let rows = sample_rows();

    // Seeded: non-finite number refused on encode.
    let mut bad_rows = rows.clone();
    bad_rows[0] = Value::record(vec![
        Value::Number(f64::NAN),
        Value::Number(1.0),
        Value::str("a"),
        Value::str("b"),
        Value::Bool(false),
        Value::Option(None),
        Value::Option(None),
        Value::Option(None),
        Value::Unit,
    ]);
    assert!(encode_rows(&bad_rows, &layout, StringOffsetUnit::Utf8Bytes).is_err());

    let valid = encode_rows(&rows, &layout, StringOffsetUnit::Utf8Bytes).unwrap();

    // Seeded 1: bad magic.
    let mut corrupt = valid.clone();
    corrupt[0] ^= 0xFF;
    assert!(decode_rows(&corrupt, &layout).is_err());

    // Seeded 2: unknown flags bit.
    let mut corrupt = valid.clone();
    corrupt[4..8].copy_from_slice(&2u32.to_le_bytes());
    assert!(decode_rows(&corrupt, &layout).is_err());

    // Seeded 3: schema hash mismatch.
    let mut corrupt = valid.clone();
    corrupt[28] ^= 1;
    assert!(decode_rows(&corrupt, &layout).is_err());

    // Seeded 4: truncated buffer.
    assert!(decode_rows(&valid[..valid.len() - 1], &layout).is_err());
    assert!(decode_rows(&valid[..12], &layout).is_err());

    // Seeded 5: non-finite number injected into row slot.
    let mut corrupt = valid.clone();
    let num_off = SLAB_HEADER_BYTES + layout.columns()[0].byte_offset;
    corrupt[num_off..num_off + 8].copy_from_slice(&f64::INFINITY.to_le_bytes());
    assert!(decode_rows(&corrupt, &layout).is_err());

    // Seeded 6: invalid bool tag (2).
    let mut corrupt = valid.clone();
    let bool_off = SLAB_HEADER_BYTES + layout.columns()[4].byte_offset;
    corrupt[bool_off] = 2;
    assert!(decode_rows(&corrupt, &layout).is_err());

    // Seeded 7: out-of-bounds string slice length.
    let mut corrupt = valid.clone();
    let str_off = SLAB_HEADER_BYTES + layout.columns()[3].byte_offset;
    corrupt[str_off + 4..str_off + 8].copy_from_slice(&999_999u32.to_le_bytes());
    assert!(decode_rows(&corrupt, &layout).is_err());

    // Seeded 8: invalid UTF-8 byte in string pool.
    let mut corrupt = valid.clone();
    let last = corrupt.len() - 1;
    corrupt[last] = 0xFF;
    assert!(decode_rows(&corrupt, &layout).is_err());

    // Seeded 9: UTF-16 slice splitting a surrogate pair ("🚀" is 2 UTF-16 code units).
    let mut utf16 = encode_rows(&rows, &layout, StringOffsetUnit::Utf16CodeUnits).unwrap();
    let row2_text = SLAB_HEADER_BYTES + 2 * layout.row_stride() + layout.columns()[3].byte_offset;
    utf16[row2_text + 4..row2_text + 8].copy_from_slice(&1u32.to_le_bytes());
    assert!(decode_rows(&utf16, &layout).is_err());
}
