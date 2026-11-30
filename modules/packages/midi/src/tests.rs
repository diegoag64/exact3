use super::*;
use exact_module_door::Binding;
use exact_module_doubles::verify_reducer_purity;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn parses_running_status_sysex_and_roundtrips() {
    let raw = [0x90, 60, 100, 64, 90, 0xF0, 0x7E, 0x01, 0xF7];
    let parsed = parse_midi_bytes(&raw).unwrap();
    assert_eq!(parsed.len(), 3);
    assert_eq!(
        parsed[1],
        MidiMessage::NoteOn {
            channel: 0,
            note: 64,
            velocity: 90
        }
    );
    assert_eq!(
        encode_midi_message(&parsed[2]).unwrap(),
        vec![0xF0, 0x7E, 0x01, 0xF7]
    );

    let mut session = MidiInputSession::new(8);
    session.push_packet(&raw).unwrap();
    assert_eq!(session.drain_batch(8).len(), 3);
    session.destroy();
}

#[test]
fn seeded_unterminated_sysex_refused_and_reducer_pure() {
    schema().validate().unwrap();
    assert_eq!(
        parse_midi_bytes(&[0xF0, 0x01, 0x02]),
        Err(MidiError::UnterminatedSysEx)
    );

    let env = StepEnv {
        now_ms: 0,
        target: Target::Macos,
        provider: "default".into(),
        grants: BTreeSet::new(),
        binding: Binding::Double,
    };
    let sched: Vec<_> = vec![ReducerInput::Call {
        request_id: 1,
        operation: "send".into(),
        args: BTreeMap::new(),
    }]
    .into_iter()
    .map(|i| (env.clone(), i))
    .collect();
    verify_reducer_purity(&MidiReducer, &sched, 0).unwrap();
}
