use super::*;
use exact_module_door::Binding;
use exact_module_doubles::verify_reducer_purity;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn filters_phantom_serial8250_and_streams_bytes() {
    let ports = filter_linux_serial_ports(&[
        LinuxSerialCandidate {
            path: "/dev/ttyS0".into(),
            driver: "serial8250".into(),
            has_physical_uart: false,
        },
        LinuxSerialCandidate {
            path: "/dev/ttyACM0".into(),
            driver: "cdc_acm".into(),
            has_physical_uart: true,
        },
    ]);
    assert_eq!(ports.len(), 1);
    assert_eq!(ports[0].path, "/dev/ttyACM0");

    let mut session = SerialReadSession::new(4);
    session.push_chunk(b"OK\r\n".to_vec()).unwrap();
    assert_eq!(session.drain(4), vec![b"OK\r\n".to_vec()]);
    session.destroy();
}

#[test]
fn seeded_nonstandard_baud_refused_and_reducer_pure() {
    schema().validate().unwrap();
    assert_eq!(
        validate_serial_config(&SerialPortConfig {
            baud_rate: 123_456,
            data_bits: 8,
            stop_bits: 1,
        }),
        Err(SerialError::UnsupportedBaudRate(123_456))
    );

    let env = StepEnv {
        now_ms: 0,
        target: Target::Linux,
        provider: "default".into(),
        grants: BTreeSet::new(),
        binding: Binding::Double,
    };
    let mut args = BTreeMap::new();
    args.insert("baudRate".into(), json!(115_200));
    let sched: Vec<_> = vec![ReducerInput::Call {
        request_id: 1,
        operation: "openPort".into(),
        args,
    }]
    .into_iter()
    .map(|i| (env.clone(), i))
    .collect();
    verify_reducer_purity(&SerialReducer, &sched, 0).unwrap();
}
