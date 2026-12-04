use exact_game_android::{
    android_keycode_to_physical, compute_abi_version, facts_from_holder_pixels, map_memory_trim,
    map_thermal_status, verify_java_activity_source, AndroidEvent, AndroidInputAdapter,
    AndroidKeyAction, AndroidMotionAction, AndroidMotionSample, AndroidTouchBatch,
    AtomicSaveWriter, PressureTracker, SaveSeq, SurfaceStage, ABI_ENTRIES, ABI_VERSION,
    ANDROID_FORMAT, KEY_TABLE,
};
use exact_game_core::PointerPhase;
use exact_game_host::{Format, HostTime, Level, Refusal, MAX_INPUTS};
use exact_game_input::Control;

const JAVA_ACTIVITY_SOURCE: &str = include_str!("../java/ExactGameActivity.java");

#[test]
fn abi_table_and_key_map_verified() {
    // Print/check ABI_VERSION matches Java source verbatim!
    verify_java_activity_source(JAVA_ACTIVITY_SOURCE).unwrap_or_else(|e| {
        panic!("Java ABI verification failed (Rust ABI_VERSION = 0x{ABI_VERSION:08X}): {e}");
    });
    assert_eq!(ABI_VERSION, compute_abi_version(ABI_ENTRIES));
    assert_eq!(ANDROID_FORMAT, Format::Rgba8Unorm);

    // Every mapped Android AKEYCODE_* must parse as a canonical W3C physical Control key.
    for &(code, name) in KEY_TABLE {
        assert_eq!(android_keycode_to_physical(code), Some(name));
        assert!(
            Control::parse(name).is_ok(),
            "Android keycode {code} mapped to unknown W3C Control '{name}'"
        );
    }
}

#[test]
fn facts_pixel_roundtrip_and_android_input_laws() {
    // Sweep representative widths/heights across 1..=8192 for BOTH dyadic and non-dyadic Android DPIs!
    let densities = [
        1.0_f32,
        1.5,
        2.0,
        2.625,
        2.75,
        3.0,
        3.5,
        4.0,
        213.0 / 160.0,
        280.0 / 160.0,
        300.0 / 160.0,
        340.0 / 160.0,
        420.0 / 160.0,
        440.0 / 160.0,
        560.0 / 160.0,
    ];
    for &d in &densities {
        for side in (1u32..=8192)
            .step_by(37)
            .chain([1, 2, 1080, 1440, 2400, 8192])
        {
            let facts = facts_from_holder_pixels(side, side, d, [48, 0, 24, 0]).unwrap();
            assert_eq!(
                facts.pixels().unwrap(),
                [side, side],
                "round-trip drift at side={side} density={d}"
            );
        }
    }

    // Input laws: ACTION_POINTER_UP releases active primary pointer without promoting finger 2;
    // historical moves arrive oldest-first and coalesce only between moves.
    let mut input = AndroidInputAdapter::new(2.0);
    input.on_touch_batch(&AndroidTouchBatch {
        action: AndroidMotionAction::Down,
        history: vec![],
        current: vec![AndroidMotionSample {
            pointer_id: 10,
            x_px: 100.0,
            y_px: 200.0,
            timestamp_ns: 1000,
        }],
    });
    // Secondary finger down is ignored.
    input.on_touch_batch(&AndroidTouchBatch {
        action: AndroidMotionAction::PointerDown { action_index: 1 },
        history: vec![],
        current: vec![
            AndroidMotionSample {
                pointer_id: 10,
                x_px: 100.0,
                y_px: 200.0,
                timestamp_ns: 1100,
            },
            AndroidMotionSample {
                pointer_id: 11,
                x_px: 400.0,
                y_px: 400.0,
                timestamp_ns: 1100,
            },
        ],
    });
    // Move batch with 2 historical samples + current -> coalesces to latest move (300/2 = 150, 240/2 = 120).
    input.on_touch_batch(&AndroidTouchBatch {
        action: AndroidMotionAction::Move,
        history: vec![
            AndroidMotionSample {
                pointer_id: 10,
                x_px: 120.0,
                y_px: 210.0,
                timestamp_ns: 1200,
            },
            AndroidMotionSample {
                pointer_id: 10,
                x_px: 140.0,
                y_px: 220.0,
                timestamp_ns: 1300,
            },
        ],
        current: vec![AndroidMotionSample {
            pointer_id: 10,
            x_px: 300.0,
            y_px: 240.0,
            timestamp_ns: 1400,
        }],
    });
    // Primary pointer (index 0, id 10) lifts while secondary finger (id 11) stays down -> ACTION_POINTER_UP!
    input.on_touch_batch(&AndroidTouchBatch {
        action: AndroidMotionAction::PointerUp { action_index: 0 },
        history: vec![],
        current: vec![
            AndroidMotionSample {
                pointer_id: 10,
                x_px: 300.0,
                y_px: 240.0,
                timestamp_ns: 1500,
            },
            AndroidMotionSample {
                pointer_id: 11,
                x_px: 400.0,
                y_px: 400.0,
                timestamp_ns: 1500,
            },
        ],
    });
    assert_eq!(input.active_pointer_id(), None);
    let drained = input.drain();
    assert_eq!(
        drained,
        vec![
            AndroidEvent::Pointer {
                at: HostTime(1000),
                phase: PointerPhase::Down,
                points: [50.0, 100.0],
            },
            AndroidEvent::Pointer {
                at: HostTime(1400),
                phase: PointerPhase::Move,
                points: [150.0, 120.0],
            },
            AndroidEvent::Pointer {
                at: HostTime(1500),
                phase: PointerPhase::Up,
                points: [150.0, 120.0],
            },
        ]
    );

    // Multi-hold capacity reservation: holding keys leaves room for every held key's release.
    let mut cap = AndroidInputAdapter::new(1.0);
    for &(code, _) in KEY_TABLE.iter().take(40) {
        cap.on_key_event(code, AndroidKeyAction::Down, 2000);
    }
    assert!(
        cap.dropped_downs > 0,
        "must reserve release slots before MAX_INPUTS"
    );
    assert!(cap.drain().len() + cap.active_holds() <= MAX_INPUTS);

    // Derived focus = resumed && window_focused.
    cap.set_window_focused(false, 3000);
    assert!(!cap.derived_focused());
    assert_eq!(
        cap.drain(),
        vec![AndroidEvent::Focus {
            at: HostTime(3000),
            focused: false,
        }]
    );

    // Pressure mapping on API 33 vs API 34.
    assert_eq!(map_thermal_status(0), Level::Nominal);
    assert_eq!(map_thermal_status(1), Level::Fair);
    assert_eq!(map_thermal_status(2), Level::Serious);
    assert_eq!(map_thermal_status(3), Level::Critical);
    assert_eq!(map_memory_trim(15, 33), Level::Critical);
    assert_eq!(map_memory_trim(15, 34), Level::Nominal);
    let mut pt = PressureTracker::new(33);
    assert_eq!(pt.on_trim(10), (Level::Serious, Level::Nominal));
    assert_eq!(pt.on_thermal(2), (Level::Serious, Level::Serious));
    assert_eq!(pt.on_start(), (Level::Nominal, Level::Serious));

    // surfaceDestroyed before first surfaceChanged releases locally without waiting on frame thread.
    let mut stage = SurfaceStage::Empty;
    stage.on_created("win-1");
    assert!(!stage.on_destroyed());
    stage.on_created("win-2");
    assert_eq!(stage.on_changed(1080, 2400), Some("win-2"));
    assert!(stage.on_destroyed());
}

#[test]
fn seeded_abi_drift_pointer_up_and_stale_save_overwrite_refused() {
    // 1. Seed AbiDrift: changing ABI_VERSION or signature in Java source is refused.
    let drifted = JAVA_ACTIVITY_SOURCE.replace("nativeOnKeyEvent", "nativeOnKeyEventV2");
    assert!(verify_java_activity_source(&drifted).is_err());

    // 2. Seed PixelRoundTripDrift: invalid density or out-of-range extent refused.
    assert!(facts_from_holder_pixels(0, 100, 2.0, [0; 4]).is_err());
    assert!(facts_from_holder_pixels(9000, 100, 2.0, [0; 4]).is_err());
    assert!(facts_from_holder_pixels(100, 100, f32::NAN, [0; 4]).is_err());

    // 3. Seed StaleSaveOverwrite: AtomicSaveWriter refuses stale sequence and preserves aside bytes.
    let dir = std::env::temp_dir().join(format!("exact-android-save-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut writer = AtomicSaveWriter::open(&dir, "drift").unwrap();
    writer
        .write_envelope(
            SaveSeq {
                mount_id: 1,
                seq: 2,
            },
            b"save-v2",
            None,
        )
        .unwrap();
    assert_eq!(writer.read_latest().as_deref(), Some(b"save-v2".as_slice()));
    assert!(writer
        .write_envelope(
            SaveSeq {
                mount_id: 1,
                seq: 1
            },
            b"stale-v1",
            None
        )
        .is_err());
    assert_eq!(
        writer.read_latest().as_deref(),
        Some(b"save-v2".as_slice()),
        "stale write must never clobber newer save"
    );
    // Aside preserves refused bytes without changing latest save.
    writer
        .write_envelope(
            SaveSeq {
                mount_id: 1,
                seq: 3,
            },
            b"corrupt-bytes",
            Some(&Refusal("corrupt".into())),
        )
        .unwrap();
    assert_eq!(writer.read_latest().as_deref(), Some(b"save-v2".as_slice()));
    assert!(dir.join("drift.aside-1-3.save").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
