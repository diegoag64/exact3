use super::*;
use exact_module_door::Binding;
use exact_module_doubles::verify_reducer_purity;
use std::collections::BTreeMap;

#[test]
fn validates_declared_and_default_icons() {
    let declared = BTreeSet::from(["dark".to_string(), "retro".to_string()]);
    validate_icon_choice(&declared, Some("dark")).unwrap();
    validate_icon_choice(&declared, None).unwrap();
}

#[test]
fn seeded_undeclared_icon_rejected_and_reducer_pure() {
    schema().validate().unwrap();
    let declared = BTreeSet::from(["dark".to_string()]);
    assert_eq!(
        validate_icon_choice(&declared, Some("missing")),
        Err(AppIconError::UndeclaredIcon("missing".into()))
    );

    let env = StepEnv {
        now_ms: 0,
        target: Target::Ios,
        provider: "default".into(),
        grants: BTreeSet::new(),
        binding: Binding::Double,
    };
    let mut args = BTreeMap::new();
    args.insert("name".into(), json!("dark"));
    let sched: Vec<_> = vec![
        ReducerInput::Call {
            request_id: 1,
            operation: "setIcon".into(),
            args,
        },
        ReducerInput::Call {
            request_id: 2,
            operation: "getIcon".into(),
            args: BTreeMap::new(),
        },
    ]
    .into_iter()
    .map(|i| (env.clone(), i))
    .collect();
    verify_reducer_purity(&AppIconReducer, &sched, 0).unwrap();
}
