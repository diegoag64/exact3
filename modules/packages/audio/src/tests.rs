use super::*;
use exact_module_door::Binding;
use exact_module_doubles::verify_reducer_purity;
use std::collections::BTreeSet;

#[test]
fn preloaded_sequencer_renders_scheduled_voices_and_clamps() {
    let mut seq = SampleSequencer::new(48_000).unwrap();
    seq.preload(SampleBuffer {
        id: "kick".into(),
        sample_rate_hz: 48_000,
        channels: 1,
        frames: vec![0.6, 0.4, 0.2],
    })
    .unwrap();
    seq.trigger("kick", 1, 1.0, false).unwrap();
    seq.trigger("kick", 1, 1.0, false).unwrap();
    let rendered = seq.render_frames(5);
    assert_eq!(rendered[0], 0.0);
    assert_eq!(rendered[1], 1.0);
    assert!((rendered[2] - 0.8).abs() < 1e-5);
    assert!((rendered[3] - 0.4).abs() < 1e-5);
    assert_eq!(seq.active_voice_count(), 0);
    seq.destroy();
}

#[test]
fn seeded_unknown_sample_refused_and_reducer_pure() {
    schema().validate().unwrap();
    let mut seq = SampleSequencer::new(48_000).unwrap();
    assert!(matches!(
        seq.trigger("missing", 0, 1.0, false),
        Err(AudioError::UnknownSample(_))
    ));

    let env = StepEnv {
        now_ms: 0,
        target: Target::Android,
        provider: "default".into(),
        grants: BTreeSet::new(),
        binding: Binding::Double,
    };
    let mut args = BTreeMap::new();
    args.insert("id".into(), json!("snare"));
    let sched: Vec<_> = vec![
        ReducerInput::Call {
            request_id: 1,
            operation: "preloadSample".into(),
            args,
        },
        ReducerInput::Call {
            request_id: 2,
            operation: "triggerSample".into(),
            args: BTreeMap::new(),
        },
    ]
    .into_iter()
    .map(|i| (env.clone(), i))
    .collect();
    verify_reducer_purity(&AudioReducer, &sched, 0).unwrap();
}
