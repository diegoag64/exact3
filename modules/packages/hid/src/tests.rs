use super::*;
use exact_module_door::Binding;
use exact_module_doubles::verify_reducer_purity;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn copies_owned_reports_emits_gap_and_closes_cleanly() {
    let mut session = HidReportSession::new(2);
    for i in 0..4u8 {
        session.ingest_report(1, &[i, i + 1]).unwrap();
    }
    let recs = session.drain(10);
    assert!(recs.iter().any(|r| matches!(
        r,
        LossTolerantRecord::Gap {
            dropped_count: 2,
            ..
        }
    )));
    session.destroy();
    assert_eq!(
        session.ingest_report(1, &[0xFF]),
        Err(HidError::DeviceClosed)
    );
}

#[test]
fn seeded_oversized_report_refused_and_reducer_pure() {
    schema().validate().unwrap();
    let mut session = HidReportSession::new(4);
    let huge = vec![0u8; MAX_HID_REPORT_BYTES + 1];
    assert!(matches!(
        session.ingest_report(0, &huge),
        Err(HidError::ReportTooLarge(_))
    ));

    let env = StepEnv {
        now_ms: 0,
        target: Target::Macos,
        provider: "default".into(),
        grants: BTreeSet::new(),
        binding: Binding::Double,
    };
    let sched: Vec<_> = vec![
        ReducerInput::Call {
            request_id: 1,
            operation: "openDevice".into(),
            args: BTreeMap::new(),
        },
        ReducerInput::Call {
            request_id: 2,
            operation: "closeDevice".into(),
            args: BTreeMap::new(),
        },
    ]
    .into_iter()
    .map(|i| (env.clone(), i))
    .collect();
    verify_reducer_purity(&HidReducer, &sched, 0).unwrap();
}
