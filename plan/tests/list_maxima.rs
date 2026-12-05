use exact_plan::{
    builder::PlanBuilder, Plan, TypeKind, TypesId, Value, EXTENDED_FORMAT_DIGEST, FORMAT_DIGEST,
};
use sha2::{Digest, Sha256};
use std::num::NonZeroU32;

fn list_plans() -> (Plan, Plan, TypesId, TypesId, TypesId) {
    let mut builder = PlanBuilder::new(1, 1);
    let number = builder.primitive(TypeKind::Number);
    let plain = builder.list(number);
    let base = builder.plan().clone();
    let cap = NonZeroU32::new(2);
    let bounded = builder.list_with_maximum(number, cap);
    assert_ne!(bounded, plain);
    assert_eq!(builder.list_with_maximum(number, cap), bounded);
    let option = builder.option(bounded);
    (base, builder.finish().unwrap(), plain, bounded, option)
}

#[test]
fn bounded_and_plain_lists_have_distinct_ids_and_wire_compatibility() {
    let (base, plan, plain, bounded, option) = list_plans();
    let cap = NonZeroU32::new(2);
    let base = base.encode();
    let bytes = plan.encode();
    assert_eq!(&bytes[8..16], &EXTENDED_FORMAT_DIGEST.to_le_bytes());
    assert_eq!(&base[8..16], &FORMAT_DIGEST.to_le_bytes());
    assert_eq!(Plan::decode(&base).unwrap().encode(), base);
    let decoded = Plan::decode(&bytes).unwrap();
    assert_eq!(decoded.encode(), bytes);
    assert_eq!(decoded.list_maximum(plain), None);
    assert_eq!(decoded.list_maximum(bounded), cap);
    assert_eq!(decoded.list_maximum(option), None);
    let longest = Value::list(vec![Value::Number(0.0); 2]);
    let overflow = Value::list(vec![Value::Number(0.0); 3]);
    assert!(Value::some(longest).conforms(&decoded, option));
    assert!(!Value::some(overflow.clone()).conforms(&decoded, option));
    assert!(overflow.conforms(&decoded, plain));

    let mut invalid = bytes;
    invalid[8..16].copy_from_slice(&FORMAT_DIGEST.to_le_bytes());
    assert!(
        Plan::decode(&invalid).is_err(),
        "the base format cannot carry bounded rows"
    );
    let mut invalid = decoded.encode();
    let last = invalid.len() - 4;
    invalid[last..].copy_from_slice(&1_u32.to_le_bytes());
    assert!(
        Plan::decode(&invalid).is_err(),
        "a non-list type cannot have a list maximum"
    );
}

fn v6_matches(bytes: &[u8], expected: &str) -> bool {
    format!("{:x}", Sha256::digest(bytes)) == expected
}

const BASE_BYTES: &str = "2d251efd00bcbfec1c6cf4e4d20496c17ed6193953f75219b6b03cbe19bf6316";
const MAXIMA_BYTES: &str = "4c94d5ef6dbcce47fc39d0700ca6fac768ce81c08c2e2bdc842d891d9e7663c0";

#[test]
fn old_encodings_and_digests_are_untouched() {
    assert_eq!(FORMAT_DIGEST, 0x82a13559339d3a29);
    assert_eq!(EXTENDED_FORMAT_DIGEST, 0x4e4710c2f16fb1ae);
    let (base, maxima, ..) = list_plans();
    for (encoding, structure, bytes_digest, structure_digest) in [
        (
            base.encode(),
            base.structure(),
            BASE_BYTES,
            "0e2fc6cef1ed8959deb60b636eca405cfde552438785812ca850d8928e62e5c7",
        ),
        (
            maxima.encode(),
            maxima.structure(),
            MAXIMA_BYTES,
            "6db53d2f734826ab27ee36ce0927a6459355f851c60a7f72053fad312c70e8be",
        ),
    ] {
        assert_eq!(
            format!("{:x}", Sha256::digest(&encoding)),
            bytes_digest,
            "v6 encoding changed"
        );
        assert_eq!(
            format!("{:x}", Sha256::digest(&structure)),
            structure_digest,
            "v6 structure changed"
        );
    }
}

#[test]
fn v6_byte_pin_detects_a_changed_encoding() {
    let (base, maxima, ..) = list_plans();
    for (plan, digest) in [(base, BASE_BYTES), (maxima, MAXIMA_BYTES)] {
        let mut bytes = plan.encode();
        bytes[16] ^= 1;
        assert!(Plan::decode(&bytes).is_ok());
        assert!(!v6_matches(&bytes, digest));
    }
}

#[path = "support/collection_symbols.rs"]
mod collection_symbols;

#[test]
#[ignore = "link check requires an unstripped test binary"]
fn a_plan_without_a_collection_never_reaches_selected_code() {
    assert!(
        !collection_symbols::has_collection_code(),
        "linked the selected collection codec"
    );
}
