//! `@exact/serial`: Serial port I/O validating POSIX/Win32 baud rates (fixing fatal
//! Linux `cfsetspeed` `EINVAL`) and correcting the inverted Linux `serial8250` filter
//! (LLP 1172.008.000 §2, §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_door::streams::LosslessStream;
use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};

pub const PACKAGE_ID: &str = "@exact/serial";

/// Standard POSIX `termios` baud rates accepted by `cfsetspeed` without `EINVAL`.
pub const STANDARD_BAUD_RATES: &[u32] = &[
    300, 1_200, 2_400, 4_800, 9_600, 19_200, 38_400, 57_600, 115_200, 230_400, 460_800, 921_600,
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SerialPortConfig {
    pub baud_rate: u32,
    pub data_bits: u8,
    pub stop_bits: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinuxSerialCandidate {
    pub path: String,
    pub driver: String,
    pub has_physical_uart: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SerialError {
    UnsupportedBaudRate(u32),
    InvalidFrameBits,
}

/// Validates serial framing and standard baud rates before calling `cfsetspeed` / `SetCommState`.
pub fn validate_serial_config(cfg: &SerialPortConfig) -> Result<(), SerialError> {
    if !STANDARD_BAUD_RATES.contains(&cfg.baud_rate) {
        return Err(SerialError::UnsupportedBaudRate(cfg.baud_rate));
    }
    if !matches!(cfg.data_bits, 7 | 8) || !matches!(cfg.stop_bits, 1 | 2) {
        return Err(SerialError::InvalidFrameBits);
    }
    Ok(())
}

/// Filters Linux `/sys/class/tty` candidates, excluding phantom `serial8250` entries
/// that have no backing physical UART (fixing exact2's inverted `serial8250` filter).
pub fn filter_linux_serial_ports(candidates: &[LinuxSerialCandidate]) -> Vec<LinuxSerialCandidate> {
    candidates
        .iter()
        .filter(|c| c.driver != "serial8250" || c.has_physical_uart)
        .cloned()
        .collect()
}

pub struct SerialReadSession {
    stream: LosslessStream<Vec<u8>>,
}

impl SerialReadSession {
    pub fn new(capacity: u32) -> Self {
        Self {
            stream: LosslessStream::new(capacity),
        }
    }

    pub fn push_chunk(&mut self, chunk: Vec<u8>) -> Result<(), String> {
        self.stream.push(chunk).map_err(|e| format!("{e:?}"))
    }

    pub fn drain(&mut self, max_items: usize) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        let _ = self.stream.drain_batch(max_items, |batch| {
            out.extend_from_slice(batch);
            Ok(())
        });
        out
    }

    pub fn destroy(&mut self) {
        self.stream.end_clean();
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "USB-serial and UART port enumeration and lossless byte streams.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "serial".into(),
            link_unit: "exact_pkg_serial_core".into(),
            shared_rust_core: Some("exact-pkg-serial".into()),
            host_services: vec![],
            grants: vec![GrantSpec::Capability {
                name: "device.serial".into(),
            }],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Serial port open, write, and lossless read streams.".into(),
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
                    "iOS restricts general USB serial ports outside MFi.",
                ),
                supported(Target::Macos, "IOKitSerialProvider"),
                refused(Target::Tvos, "tvOS does not expose serial ports."),
                supported(Target::Android, "AndroidUsbSerialProvider"),
                supported(Target::Web, "WebSerialApiProvider"),
                supported(Target::Linux, "TermiosLinuxSerialProvider"),
                supported(Target::Windows, "Win32ComPortProvider"),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            op("listPorts", "Enumerate physical serial ports."),
            op(
                "openPort",
                "Open a serial port with validated baud rate and framing.",
            ),
            op("write", "Write raw bytes to an open serial port."),
        ],
        published_values: vec![],
        streams: vec![StreamDecl {
            name: "bytes".into(),
            slice: "serial".into(),
            item: TypeRef::Bytes {
                max_bytes: Some(16_384),
            },
            contract: StreamContract::Lossless { capacity: 128 },
            grants: vec![],
            doc: "Lossless incoming serial byte chunks.".into(),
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
        slice: "serial".into(),
        affinity: ExecutionAffinity::Pool,
        sync_from_owner: false,
        args: vec![],
        result: TypeRef::Unit,
        errors: vec!["UnsupportedBaudRate".into(), "InvalidFrameBits".into()],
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
pub struct SerialReducer;

impl L1Reducer for SerialReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "openBaud": null }),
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
            if operation == "openPort" {
                let baud = args
                    .get("baudRate")
                    .and_then(Json::as_u64)
                    .unwrap_or(115_200) as u32;
                let cfg = SerialPortConfig {
                    baud_rate: baud,
                    data_bits: 8,
                    stop_bits: 1,
                };
                if validate_serial_config(&cfg).is_err() {
                    return (
                        next,
                        vec![ReducerEffect::Reply {
                            request_id: *request_id,
                            result: Err("UnsupportedBaudRate".into()),
                        }],
                    );
                }
                next.session["openBaud"] = json!(baud);
                return (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(Json::Null),
                    }],
                );
            }
        }
        (next, vec![])
    }
}
