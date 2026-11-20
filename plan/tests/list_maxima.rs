use exact_plan::{
    builder::PlanBuilder, Plan, TypeKind, Value, EXTENDED_FORMAT_DIGEST, FORMAT_DIGEST,
};
use std::num::NonZeroU32;

#[test]
fn bounded_and_plain_lists_have_distinct_ids_and_wire_compatibility() {
    let mut builder = PlanBuilder::new(1, 1);
    let number = builder.primitive(TypeKind::Number);
    let plain = builder.list(number);
    let base = builder.plan().encode();
    let cap = NonZeroU32::new(2);
    let bounded = builder.list_with_maximum(number, cap);
    assert_ne!(bounded, plain);
    assert_eq!(builder.list_with_maximum(number, cap), bounded);
    let option = builder.option(bounded);
    let plan = builder.finish().unwrap();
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
