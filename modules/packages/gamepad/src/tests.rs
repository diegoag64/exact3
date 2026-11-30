use super::*;
use exact_module_door::Binding;
use exact_module_doubles::verify_reducer_purity;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn normalizes_deadzone_and_emits_gap_on_overrun() {
    assert_eq!(normalize_axis(0.05, 0.1), 0.0);
    assert_eq!(normalize_axis(f32::NAN, 0.1), 0.0);
    assert!((normalize_axis(1.0, 0.1) - 1.0).abs() < 1e-6);
    assert!((normalize_axis(-0.55, 0.1) + 0.5).abs() < 1e-5);

    let mut stream = GamepadStream::new(2);
    for i in 0..5u64 {
        stream.push_snapshot(GamepadSnapshot {
            controller_index: 5, // beyond XInput's 4-slot ceiling
            buttons_mask: i as u32,
            axes: [0.0; 4],
            timestamp_ms: i * 8,
        });
    }
    let recs = stream.drain(10);
    assert!(recs.iter().any(|r| matches!(
        r,
        LossTolerantRecord::Gap {
            dropped_count: 3,
            ..
        }
    )));
    stream.destroy();
}

#[test]
fn seeded_schema_valid_and_reducer_pure() {
    schema().validate().unwrap();
    let env = StepEnv {
        now_ms: 0,
        target: Target::Windows,
        provider: "default".into(),
        grants: BTreeSet::new(),
        binding: Binding::Double,
    };
    let sched: Vec<_> = vec![
        ReducerInput::Stimulus {
            kind: "connected".into(),
            payload: json!({ "connectedId": "pad-5" }),
        },
        ReducerInput::Call {
            request_id: 1,
            operation: "listControllers".into(),
            args: BTreeMap::new(),
        },
    ]
    .into_iter()
    .map(|i| (env.clone(), i))
    .collect();
    verify_reducer_purity(&GamepadReducer, &sched, 0).unwrap();
}
