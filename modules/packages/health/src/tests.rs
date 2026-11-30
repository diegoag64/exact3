use super::*;

#[test]
fn anchored_sync_handles_null_after_and_validates_units_and_wall_clock() {
    schema().validate().unwrap();
    let mut store = HealthAnchorStore::default();
    let a1 = store
        .write_sample(HealthSample {
            id: "hr-1".into(),
            kind: HealthRecordKind::HeartRateBpm,
            value: 64.0,
            unit: HealthUnit::CountPerMin,
            start_epoch_ms: 1_750_000_000_000,
            end_epoch_ms: 1_750_000_060_000,
        })
        .unwrap();
    let (first_page, anchor) = store.query_anchored(None, 50).unwrap();
    assert_eq!(first_page.len(), 1);
    assert_eq!(anchor, a1);
    let (next_page, _) = store.query_anchored(Some(anchor), 50).unwrap();
    assert!(next_page.is_empty());
}

#[test]
fn seeded_refuses_monotonic_uptime_timestamp_and_incompatible_hkunit() {
    // Rejects monotonic-clock uptime (e.g. 500_000 ms since boot) mistaken for Unix epoch.
    assert_eq!(
        validate_sample(&HealthSample {
            id: "bad-clock".into(),
            kind: HealthRecordKind::HeartRateBpm,
            value: 70.0,
            unit: HealthUnit::CountPerMin,
            start_epoch_ms: 500_000,
            end_epoch_ms: 501_000,
        }),
        Err(HealthError::MonotonicClockRefused(500_000))
    );
    // Rejects mismatched HKUnit before native HealthKit ObjC exception can fire.
    assert!(matches!(
        validate_sample(&HealthSample {
            id: "bad-unit".into(),
            kind: HealthRecordKind::HeartRateBpm,
            value: 70.0,
            unit: HealthUnit::Kilogram,
            start_epoch_ms: 1_750_000_000_000,
            end_epoch_ms: 1_750_000_060_000,
        }),
        Err(HealthError::IncompatibleUnit { .. })
    ));
}
