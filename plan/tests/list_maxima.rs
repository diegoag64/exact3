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

const BASE_BYTES: &str = "dd7096f6106716fff5cbe9ff538a8d687c7ee3adb42599d1fb9367b364fdbb62";
const MAXIMA_BYTES: &str = "97639b7f414bba1c4fd2607ddc9357069fd0c642559127d215e0871def3dcb7b";

#[test]
fn old_encodings_and_digests_are_untouched() {
    assert_eq!(FORMAT_DIGEST, 0x3daffca56b8b48ed);
    assert_eq!(EXTENDED_FORMAT_DIGEST, 0xb1d9edde1bf97323);
    let (base, maxima, ..) = list_plans();
    for (encoding, structure, bytes_digest, structure_digest) in [
        (
            base.encode(),
            base.structure(),
            BASE_BYTES,
            "66772c5cd2abc81325c4f7860997fe571d7483f86fb25472d8a89b9a5d61a372",
        ),
        (
            maxima.encode(),
            maxima.structure(),
            MAXIMA_BYTES,
            "48ebd265c83b1f3fdb2a358cd362911284f70aabd2cd0aa33a13d3a89408d367",
        ),
    ] {
        assert!(v6_matches(&encoding, bytes_digest), "v6 encoding changed");
        assert!(
            v6_matches(&structure, structure_digest),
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
