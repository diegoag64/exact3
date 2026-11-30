use super::*;

#[test]
fn ahap_to_android_waveform_compilation_works() {
    schema().validate().unwrap();
    let wf = compile_android_waveform(&[
        HapticEvent {
            kind: HapticEventKind::Transient,
            time_ms: 0,
            duration_ms: 20,
            intensity: 0.8,
            sharpness: 0.5,
        },
        HapticEvent {
            kind: HapticEventKind::Continuous,
            time_ms: 100,
            duration_ms: 120,
            intensity: 1.0,
            sharpness: 0.4,
        },
    ])
    .unwrap();
    assert_eq!(wf.timings_ms, vec![20, 80, 120]);
    assert_eq!(wf.amplitudes, vec![204, 0, 255]);
}

#[test]
fn seeded_refuses_empty_pattern_and_out_of_range_intensity() {
    assert_eq!(
        compile_android_waveform(&[]),
        Err(HapticsError::EmptyPattern)
    );
    assert!(matches!(
        compile_android_waveform(&[HapticEvent {
            kind: HapticEventKind::Continuous,
            time_ms: 0,
            duration_ms: 0,
            intensity: 1.5,
            sharpness: 0.5,
        }]),
        Err(HapticsError::InvalidParameter(_))
    ));
}
