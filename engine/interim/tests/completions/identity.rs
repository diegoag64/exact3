use super::*;
#[path = "../../../api/tests/completions/private_fields.rs"]
mod fields;
fn make() -> Interim {
    let source = include_str!("../../../api/tests/completions/app.contract");
    let plan = contract::compile(source).unwrap().encode();
    struct Fixed;
    impl Platform for Fixed {
        fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
            Metrics {
                width: 40.,
                height: size,
                baseline: size,
            }
        }
    }
    Interim::from_plan(&plan, 7, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL).unwrap()
}
fn change(cap: &mut Capability, field: usize) {
    match field {
        0 => cap.0.session += 1,
        1 => cap.0.generation += 1,
        2 => cap.0.owner += 1,
        _ => unreachable!(),
    }
}
#[test]
fn completion_capability_fields_match_the_inventory() {
    fields::check(make, change, None).unwrap();
}
#[test]
fn completion_capability_seeded_comparison_claim_is_refused() {
    for field in 0..3 {
        assert!(fields::check(make, change, Some(field)).is_err());
    }
}
