use super::*;
use exact_module_door::Binding;
use exact_module_doubles::verify_reducer_purity;
use std::collections::BTreeMap;

#[test]
fn validates_claim_transfer_and_clear_halt_on_macos_usb() {
    let mut lease = UsbDeviceLease::default();
    assert_eq!(
        lease.validate_transfer(0, 1, TransferDirection::In, 64),
        Err(UsbError::InterfaceNotClaimed(0))
    );
    lease.claim_interface(0);
    assert_eq!(
        lease
            .validate_transfer(0, 1, TransferDirection::In, 64)
            .unwrap(),
        0x81
    );
    assert_eq!(
        lease
            .validate_transfer(0, 2, TransferDirection::Out, 64)
            .unwrap(),
        0x02
    );
    lease.mark_stalled(1);
    assert_eq!(
        lease.validate_transfer(0, 1, TransferDirection::In, 64),
        Err(UsbError::EndpointStalled(1))
    );
    lease.clear_halt(1).unwrap();
    lease
        .validate_transfer(0, 1, TransferDirection::In, 64)
        .unwrap();
    lease.destroy();
}

#[test]
fn seeded_invalid_endpoint_refused_and_reducer_pure() {
    schema().validate().unwrap();
    assert_eq!(
        endpoint_address(0, TransferDirection::In),
        Err(UsbError::InvalidEndpoint(0))
    );
    let env = StepEnv {
        now_ms: 0,
        target: Target::Macos,
        provider: "default".into(),
        grants: BTreeSet::new(),
        binding: Binding::Double,
    };
    let mut args = BTreeMap::new();
    args.insert("interface".into(), json!(0));
    let sched: Vec<_> = vec![
        ReducerInput::Call {
            request_id: 1,
            operation: "claimInterface".into(),
            args,
        },
        ReducerInput::Call {
            request_id: 2,
            operation: "clearHalt".into(),
            args: BTreeMap::new(),
        },
    ]
    .into_iter()
    .map(|i| (env.clone(), i))
    .collect();
    verify_reducer_purity(&UsbReducer, &sched, 0).unwrap();
}
