use super::*;
use exact_module_door::Binding;
use exact_module_doubles::verify_reducer_purity;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn ndef_encode_decode_roundtrip_short_and_long() {
    let records = vec![
        NdefRecord {
            tnf: NdefTnf::WellKnown,
            record_type: b"U".to_vec(),
            id: b"1".to_vec(),
            payload: b"\x04exact.dev".to_vec(),
        },
        NdefRecord {
            tnf: NdefTnf::MimeMedia,
            record_type: b"text/plain".to_vec(),
            id: vec![],
            payload: vec![b'x'; 300],
        },
    ];
    let bytes = prepare_ndef_write(true, &records).unwrap();
    let decoded = decode_ndef(&bytes).unwrap();
    assert_eq!(decoded, records);
}

#[test]
fn seeded_radio_off_fails_immediately_and_reducer_pure() {
    schema().validate().unwrap();
    let rec = vec![NdefRecord {
        tnf: NdefTnf::WellKnown,
        record_type: b"T".to_vec(),
        id: vec![],
        payload: b"ok".to_vec(),
    }];
    assert_eq!(prepare_ndef_write(false, &rec), Err(NfcError::RadioOff));

    let env = StepEnv {
        now_ms: 0,
        target: Target::Android,
        provider: "default".into(),
        grants: BTreeSet::new(),
        binding: Binding::Double,
    };
    let sched: Vec<_> = vec![
        ReducerInput::Stimulus {
            kind: "radio".into(),
            payload: json!({ "radioOn": false }),
        },
        ReducerInput::Call {
            request_id: 1,
            operation: "writeTag".into(),
            args: BTreeMap::new(),
        },
    ]
    .into_iter()
    .map(|i| (env.clone(), i))
    .collect();
    verify_reducer_purity(&NfcReducer, &sched, 0).unwrap();
}
