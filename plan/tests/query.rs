//! Query declarations use the generated format and its validating readers.
use exact_plan::{builder::PlanBuilder, Plan, PlanError, QueryParamsRow, StrId};

#[test]
fn query_table_round_trips_in_owned_and_lent_plans() {
    let mut b = PlanBuilder::new(1, 2);
    b.query_param("a");
    b.query_param("z");
    let plan = b.finish().unwrap();
    let bytes = plan.encode();
    for decoded in [
        Plan::decode(&bytes).unwrap(),
        Plan::decode_static(Box::leak(bytes.clone().into_boxed_slice())).unwrap(),
    ] {
        assert_eq!(decoded.query_params, plan.query_params);
        assert_eq!(decoded.encode(), bytes);
    }
    let mut empty = plan.clone();
    empty.query_params.clear();
    assert_eq!(bytes.len() - empty.encode().len(), 12);
}

#[test]
fn empty_query_table_has_no_wire_count_and_a_seeded_count_is_refused() {
    let plan = PlanBuilder::new(1, 2).finish().unwrap();
    let mut bytes = plan.encode();
    assert!(Plan::decode(&bytes).unwrap().query_params.is_empty());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    assert!(matches!(
        Plan::decode(&bytes),
        Err(PlanError::TrailingBytes(4))
    ));
}

#[test]
fn truncated_query_rows_and_invalid_names_are_refused() {
    let mut b = PlanBuilder::new(1, 2);
    b.query_param("q");
    let plan = b.finish().unwrap();
    let mut bytes = plan.encode();
    bytes.pop();
    assert!(Plan::decode(&bytes).is_err());
    let mut plan = plan;
    plan.query_params.push(QueryParamsRow {
        name: StrId(u32::MAX),
    });
    assert!(plan.validate().is_err());
    assert!(Plan::decode(&plan.encode()).is_err());
}
