use super::*;
use exact_module_door::Binding;
use exact_module_doubles::verify_reducer_purity;
use std::collections::BTreeMap;

#[test]
fn android_projection_ignores_apple_symbol() {
    let items = vec![QuickActionItem {
        id: "compose".into(),
        title: "New Note".into(),
        subtitle: None,
        route: "/compose".into(),
        apple_symbol: Some("square.and.pencil".into()),
        android_icon: None,
    }];
    let projected = project_android_shortcuts(&items).unwrap();
    assert_eq!(projected.len(), 1);
    assert_eq!(projected[0].icon_resource, None);
    assert_eq!(projected[0].route, "/compose");
}

#[test]
fn seeded_mobile_limit_and_duplicate_rejected() {
    schema().validate().unwrap();
    let too_many: Vec<_> = (0..5)
        .map(|i| QuickActionItem {
            id: format!("id-{i}"),
            title: format!("Item {i}"),
            subtitle: None,
            route: format!("/item/{i}"),
            apple_symbol: None,
            android_icon: None,
        })
        .collect();
    assert!(matches!(
        validate_quick_actions(&too_many, Target::Ios),
        Err(QuickActionError::TooManyItems { max: 4, got: 5 })
    ));

    let env = StepEnv {
        now_ms: 0,
        target: Target::Ios,
        provider: "default".into(),
        grants: BTreeSet::new(),
        binding: Binding::Double,
    };
    let sched: Vec<_> = vec![ReducerInput::Call {
        request_id: 1,
        operation: "clearShortcuts".into(),
        args: BTreeMap::new(),
    }]
    .into_iter()
    .map(|i| (env.clone(), i))
    .collect();
    verify_reducer_purity(&QuickActionsReducer, &sched, 0).unwrap();
}
