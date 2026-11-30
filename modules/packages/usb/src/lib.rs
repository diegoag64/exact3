//! `@exact/usb`: USB bulk/interrupt transfers (`transferIn`, `transferOut`, `clearHalt`)
//! with interface claim leases and macOS `IOUSBHost` parity (LLP 1172.008.000 §2, §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::collections::BTreeSet;

pub const PACKAGE_ID: &str = "@exact/usb";
pub const MAX_TRANSFER_BYTES: usize = 1_048_576;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TransferDirection {
    In,
    Out,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsbError {
    InterfaceNotClaimed(u8),
    InvalidEndpoint(u8),
    TransferTooLarge(usize),
    EndpointStalled(u8),
}

/// Validates USB endpoint address (1..=15) and direction bit before invoking IOUSBHost/WinUSB/libusb.
pub fn endpoint_address(endpoint_number: u8, direction: TransferDirection) -> Result<u8, UsbError> {
    if endpoint_number == 0 || endpoint_number > 15 {
        return Err(UsbError::InvalidEndpoint(endpoint_number));
    }
    let dir_bit = match direction {
        TransferDirection::In => 0x80,
        TransferDirection::Out => 0x00,
    };
    Ok(dir_bit | endpoint_number)
}

/// Session-scoped USB interface claim and stall tracker.
#[derive(Clone, Debug, Default)]
pub struct UsbDeviceLease {
    claimed_interfaces: BTreeSet<u8>,
    stalled_endpoints: BTreeSet<u8>,
}

impl UsbDeviceLease {
    pub fn claim_interface(&mut self, iface: u8) {
        self.claimed_interfaces.insert(iface);
    }

    pub fn release_interface(&mut self, iface: u8) {
        self.claimed_interfaces.remove(&iface);
    }

    pub fn mark_stalled(&mut self, endpoint: u8) {
        self.stalled_endpoints.insert(endpoint);
    }

    pub fn clear_halt(&mut self, endpoint: u8) -> Result<(), UsbError> {
        if endpoint == 0 || endpoint > 15 {
            return Err(UsbError::InvalidEndpoint(endpoint));
        }
        self.stalled_endpoints.remove(&endpoint);
        Ok(())
    }

    pub fn validate_transfer(
        &self,
        iface: u8,
        endpoint: u8,
        direction: TransferDirection,
        byte_len: usize,
    ) -> Result<u8, UsbError> {
        if !self.claimed_interfaces.contains(&iface) {
            return Err(UsbError::InterfaceNotClaimed(iface));
        }
        let addr = endpoint_address(endpoint, direction)?;
        if self.stalled_endpoints.contains(&endpoint) {
            return Err(UsbError::EndpointStalled(endpoint));
        }
        if byte_len > MAX_TRANSFER_BYTES {
            return Err(UsbError::TransferTooLarge(byte_len));
        }
        Ok(addr)
    }

    pub fn destroy(&mut self) {
        self.claimed_interfaces.clear();
        self.stalled_endpoints.clear();
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "USB bulk and interrupt transfers including macOS IOUSBHost transferIn/Out/clearHalt."
            .into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "usb".into(),
            link_unit: "exact_pkg_usb_core".into(),
            shared_rust_core: Some("exact-pkg-usb".into()),
            host_services: vec![],
            grants: vec![GrantSpec::Capability {
                name: "device.usb".into(),
            }],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "USB device claiming and bulk/interrupt endpoint transfers.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![
                Target::Macos,
                Target::Android,
                Target::Web,
                Target::Linux,
                Target::Windows,
            ],
            targets: vec![
                refused(
                    Target::Ios,
                    "iOS does not expose raw user-space USB endpoints.",
                ),
                supported(Target::Macos, "IOUsbHostProvider"),
                refused(Target::Tvos, "tvOS does not expose raw USB devices."),
                supported(Target::Android, "AndroidUsbManagerProvider"),
                supported(Target::Web, "WebUsbProvider"),
                supported(Target::Linux, "UsbfsLinuxProvider"),
                supported(Target::Windows, "WinUsbProvider"),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            op(
                "claimInterface",
                "Claim exclusive access to a USB interface.",
            ),
            op(
                "transferIn",
                "Read bytes from an IN bulk/interrupt endpoint.",
            ),
            op(
                "transferOut",
                "Write bytes to an OUT bulk/interrupt endpoint.",
            ),
            op("clearHalt", "Clear a STALL halt condition on an endpoint."),
        ],
        published_values: vec![],
        streams: vec![],
        views: vec![],
        activation_roots: vec![],
    }
}

fn supported(target: Target, binding: &str) -> TargetSupport {
    TargetSupport {
        target,
        supported: true,
        min_os: None,
        refusal_reason: None,
        binding: Some(binding.into()),
        predicates: vec![],
        receipt_class: ReceiptClass::PeripheralRig,
    }
}

fn refused(target: Target, reason: &str) -> TargetSupport {
    TargetSupport {
        target,
        supported: false,
        min_os: None,
        refusal_reason: Some(reason.into()),
        binding: None,
        predicates: vec![],
        receipt_class: ReceiptClass::PeripheralRig,
    }
}

fn op(name: &str, doc: &str) -> OperationDecl {
    OperationDecl {
        name: name.into(),
        slice: "usb".into(),
        affinity: ExecutionAffinity::Pool,
        sync_from_owner: false,
        args: vec![],
        result: TypeRef::Unit,
        errors: vec!["InterfaceNotClaimed".into(), "EndpointStalled".into()],
        resources: vec![],
        coordinators: vec![],
        contention: ContentionPolicy::Queue,
        retain_lease_across_callbacks: false,
        callbacks: vec![],
        durable: None,
        grants: vec![],
        requires_user_activation: false,
        requires_foreground: false,
        doc: doc.into(),
    }
}

#[derive(Default)]
pub struct UsbReducer;

impl L1Reducer for UsbReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "claimed": [], "halted": [] }),
            durable: Json::Null,
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        _env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        let mut next = state.clone();
        if let ReducerInput::Call {
            request_id,
            operation,
            args,
        } = input
        {
            match operation.as_str() {
                "claimInterface" => {
                    let iface = args.get("interface").and_then(Json::as_u64).unwrap_or(0);
                    if let Some(arr) = next.session["claimed"].as_array_mut() {
                        if !arr.iter().any(|v| v.as_u64() == Some(iface)) {
                            arr.push(json!(iface));
                        }
                    }
                    return (
                        next,
                        vec![ReducerEffect::Reply {
                            request_id: *request_id,
                            result: Ok(Json::Null),
                        }],
                    );
                }
                "clearHalt" => {
                    next.session["halted"] = json!([]);
                    return (
                        next,
                        vec![ReducerEffect::Reply {
                            request_id: *request_id,
                            result: Ok(Json::Null),
                        }],
                    );
                }
                _ => {}
            }
        }
        (next, vec![])
    }
}
