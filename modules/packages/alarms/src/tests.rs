use super::*;
use exact_module_door::Binding;
use exact_module_doubles::verify_reducer_purity;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn registry_blocks_double_boot_and_keeps_status_readonly() {
    let mut reg = AlarmRegistry::default();
    assert_eq!(reg.alarm_status(), AlarmPermission::Granted);
    reg.schedule(
        AlarmSpec {
            id: "wake-1".into(),
            fire_at_ms: 5_000,
            label: "Morning".into(),
            allow_while_idle: true,
        },
        1_000,
    )
    .unwrap();
    assert_eq!(reg.rearm_on_boot("boot-42", 2_000).len(), 1);
    assert!(reg.rearm_on_boot("boot-42", 2_000).is_empty());
    assert_eq!(reg.alarm_status(), AlarmPermission::Granted);
    assert!(reg.cancel("wake-1"));
    assert!(reg.list().is_empty());
}

#[test]
fn seeded_past_fire_time_refused_and_reducer_pure() {
    schema().validate().unwrap();
    assert_eq!(
        validate_alarm(
            &AlarmSpec {
                id: "bad".into(),
                fire_at_ms: 500,
                label: "Past".into(),
                allow_while_idle: false,
            },
            1_000,
        ),
        Err(AlarmError::InvalidFireTime)
    );
    let env = StepEnv {
        now_ms: 1_000,
        target: Target::Android,
        provider: "default".into(),
        grants: BTreeSet::new(),
        binding: Binding::Double,
    };
    let mut args = BTreeMap::new();
    args.insert("id".into(), json!("a1"));
    args.insert("fireAtMs".into(), json!(4_000));
    let inputs = vec![
        ReducerInput::Call {
            request_id: 1,
            operation: "scheduleAlarm".into(),
            args,
        },
        ReducerInput::Call {
            request_id: 2,
            operation: "alarmStatus".into(),
            args: BTreeMap::new(),
        },
    ];
    let sched: Vec<_> = inputs.into_iter().map(|i| (env.clone(), i)).collect();
    verify_reducer_purity(&AlarmsReducer, &sched, 1).unwrap();
}
