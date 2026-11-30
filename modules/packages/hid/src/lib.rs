//! `@exact/hid`: USB and Bluetooth HID owned-buffer report streams closing Apple's
//! `passRetained` leak and dangling callback buffer UB (LLP 1172.008.000 §2, §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_door::streams::{LossTolerantRecord, LossTolerantStream};
use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};

pub const PACKAGE_ID: &str = "@exact/hid";
pub const MAX_HID_REPORT_BYTES: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HidReport {
    pub report_id: u8,
    /// Owned byte buffer copied out before the OS callback returns (eliminating dangling pointer UB).
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HidError {
    EmptyReport,
    ReportTooLarge(usize),
    DeviceClosed,
}

/// Owned-buffer HID report session enforcing bounded sizes, `Gap` overrun signaling, and `destroy()`.
pub struct HidReportSession {
    open: bool,
    stream: LossTolerantStream<HidReport>,
}

impl HidReportSession {
    pub fn new(capacity: u32) -> Self {
        Self {
            open: true,
            stream: LossTolerantStream::new(capacity),
        }
    }

    pub fn ingest_report(&mut self, report_id: u8, slice: &[u8]) -> Result<(), HidError> {
        if !self.open {
            return Err(HidError::DeviceClosed);
        }
        if slice.is_empty() {
            return Err(HidError::EmptyReport);
        }
        if slice.len() > MAX_HID_REPORT_BYTES {
            return Err(HidError::ReportTooLarge(slice.len()));
        }
        self.stream.push(HidReport {
            report_id,
            data: slice.to_vec(),
        });
        Ok(())
    }

    pub fn drain(&mut self, max_items: usize) -> Vec<LossTolerantRecord<HidReport>> {
        let mut out = Vec::new();
        let _ = self.stream.drain_batch(max_items, |batch| {
            out.extend_from_slice(batch);
            Ok(())
        });
        out
    }

    pub fn destroy(&mut self) {
        self.open = false;
        self.stream.end();
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "USB and Bluetooth HID input/output/feature reports with owned-buffer streams.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "hid".into(),
            link_unit: "exact_pkg_hid_core".into(),
            shared_rust_core: Some("exact-pkg-hid".into()),
            host_services: vec![],
            grants: vec![GrantSpec::Capability {
                name: "device.hid".into(),
            }],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "HID device enumeration, output/feature reports, and loss-tolerant input streams."
                .into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Macos, Target::Web, Target::Linux, Target::Windows],
            targets: vec![
                refused(
                    Target::Ios,
                    "iOS does not expose raw IOHIDManager devices to apps.",
                ),
                supported(Target::Macos, "IOHidManagerOwnedProvider"),
                refused(Target::Tvos, "tvOS does not expose raw HID reports."),
                refused(
                    Target::Android,
                    "Android exposes raw USB peripherals via @exact/usb.",
                ),
                supported(Target::Web, "WebHidProvider"),
                supported(Target::Linux, "HidrawLinuxProvider"),
                supported(Target::Windows, "Win32HidProvider"),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            op("openDevice", "Open a granted HID peripheral."),
            op("sendReport", "Send a bounded HID output report."),
            op(
                "closeDevice",
                "Close the HID peripheral and release owned buffers.",
            ),
        ],
        published_values: vec![],
        streams: vec![StreamDecl {
            name: "reports".into(),
            slice: "hid".into(),
            item: TypeRef::Bytes {
                max_bytes: Some(MAX_HID_REPORT_BYTES as u32),
            },
            contract: StreamContract::LossTolerant { capacity: 64 },
            grants: vec![],
            doc: "Loss-tolerant incoming HID report stream with Gap markers.".into(),
        }],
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
        slice: "hid".into(),
        affinity: ExecutionAffinity::Pool,
        sync_from_owner: false,
        args: vec![],
        result: TypeRef::Unit,
        errors: vec!["DeviceClosed".into(), "ReportTooLarge".into()],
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
pub struct HidReducer;

impl L1Reducer for HidReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "open": false }),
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
            ..
        } = input
        {
            match operation.as_str() {
                "openDevice" => {
                    next.session["open"] = json!(true);
                    return (
                        next,
                        vec![ReducerEffect::Reply {
                            request_id: *request_id,
                            result: Ok(Json::Null),
                        }],
                    );
                }
                "closeDevice" => {
                    next.session["open"] = json!(false);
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
