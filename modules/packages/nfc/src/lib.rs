//! `@exact/nfc`: NDEF record encoder/decoder with upfront radio-state verification
//! closing Android's radio-off write hang (LLP 1172.008.000 §2, §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};

pub const PACKAGE_ID: &str = "@exact/nfc";
pub const MAX_NDEF_BYTES: usize = 32_768;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NdefTnf {
    Empty = 0,
    WellKnown = 1,
    MimeMedia = 2,
    AbsoluteUri = 3,
    External = 4,
    Unknown = 5,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NdefRecord {
    pub tnf: NdefTnf,
    pub record_type: Vec<u8>,
    pub id: Vec<u8>,
    pub payload: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NfcError {
    RadioOff,
    EmptyMessage,
    MessageTooLarge(usize),
    MalformedNdef(String),
}

/// Encodes NDEF records into an NFC Forum binary message with MB/ME/SR/IL flags.
pub fn encode_ndef(records: &[NdefRecord]) -> Result<Vec<u8>, NfcError> {
    if records.is_empty() {
        return Err(NfcError::EmptyMessage);
    }
    let mut out = Vec::new();
    for (idx, rec) in records.iter().enumerate() {
        if rec.record_type.len() > 255 || rec.id.len() > 255 {
            return Err(NfcError::MalformedNdef(
                "type or id exceeds 255 bytes".into(),
            ));
        }
        let mut header = rec.tnf as u8;
        if idx == 0 {
            header |= 0x80; // MB
        }
        if idx + 1 == records.len() {
            header |= 0x40; // ME
        }
        let short_rec = rec.payload.len() <= 255;
        if short_rec {
            header |= 0x10; // SR
        }
        if !rec.id.is_empty() {
            header |= 0x08; // IL
        }
        out.push(header);
        out.push(rec.record_type.len() as u8);
        if short_rec {
            out.push(rec.payload.len() as u8);
        } else {
            out.extend_from_slice(&(rec.payload.len() as u32).to_be_bytes());
        }
        if !rec.id.is_empty() {
            out.push(rec.id.len() as u8);
        }
        out.extend_from_slice(&rec.record_type);
        out.extend_from_slice(&rec.id);
        out.extend_from_slice(&rec.payload);
        if out.len() > MAX_NDEF_BYTES {
            return Err(NfcError::MessageTooLarge(out.len()));
        }
    }
    Ok(out)
}

/// Decodes an NFC Forum NDEF binary message into typed records.
pub fn decode_ndef(bytes: &[u8]) -> Result<Vec<NdefRecord>, NfcError> {
    if bytes.is_empty() {
        return Err(NfcError::EmptyMessage);
    }
    if bytes.len() > MAX_NDEF_BYTES {
        return Err(NfcError::MessageTooLarge(bytes.len()));
    }
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let header = bytes[i];
        i += 1;
        let tnf = match header & 0x07 {
            0 => NdefTnf::Empty,
            1 => NdefTnf::WellKnown,
            2 => NdefTnf::MimeMedia,
            3 => NdefTnf::AbsoluteUri,
            4 => NdefTnf::External,
            5 => NdefTnf::Unknown,
            other => {
                return Err(NfcError::MalformedNdef(format!("unsupported TNF {other}")));
            }
        };
        let short_rec = (header & 0x10) != 0;
        let has_id = (header & 0x08) != 0;
        let is_end = (header & 0x40) != 0;

        if i >= bytes.len() {
            return Err(NfcError::MalformedNdef("missing type length".into()));
        }
        let type_len = bytes[i] as usize;
        i += 1;

        let payload_len = if short_rec {
            if i >= bytes.len() {
                return Err(NfcError::MalformedNdef(
                    "missing short payload length".into(),
                ));
            }
            let len = bytes[i] as usize;
            i += 1;
            len
        } else {
            if i + 4 > bytes.len() {
                return Err(NfcError::MalformedNdef(
                    "missing 32-bit payload length".into(),
                ));
            }
            let len =
                u32::from_be_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]) as usize;
            i += 4;
            len
        };

        let id_len = if has_id {
            if i >= bytes.len() {
                return Err(NfcError::MalformedNdef("missing id length".into()));
            }
            let len = bytes[i] as usize;
            i += 1;
            len
        } else {
            0
        };

        let total = type_len
            .checked_add(id_len)
            .and_then(|n| n.checked_add(payload_len))
            .ok_or_else(|| NfcError::MalformedNdef("length overflow".into()))?;
        if i + total > bytes.len() {
            return Err(NfcError::MalformedNdef("truncated NDEF record".into()));
        }
        let record_type = bytes[i..i + type_len].to_vec();
        i += type_len;
        let id = bytes[i..i + id_len].to_vec();
        i += id_len;
        let payload = bytes[i..i + payload_len].to_vec();
        i += payload_len;

        out.push(NdefRecord {
            tnf,
            record_type,
            id,
            payload,
        });
        if is_end {
            break;
        }
    }
    Ok(out)
}

/// Guards an NFC tag write so radio-off immediately fails with `NfcError::RadioOff`
/// instead of hanging indefinitely on Android.
pub fn prepare_ndef_write(
    radio_enabled: bool,
    records: &[NdefRecord],
) -> Result<Vec<u8>, NfcError> {
    if !radio_enabled {
        return Err(NfcError::RadioOff);
    }
    encode_ndef(records)
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "NFC NDEF tag reading and writing with immediate radio-off refusal.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "ndef".into(),
            link_unit: "exact_pkg_nfc_ndef".into(),
            shared_rust_core: Some("exact-pkg-nfc".into()),
            host_services: vec![],
            grants: vec![GrantSpec::Capability {
                name: "device.nfc".into(),
            }],
            contributions: vec![
                BundleContribution::InfoPlist {
                    key: "NFCReaderUsageDescription".into(),
                    value: "Read and write NFC tags.".into(),
                },
                BundleContribution::AndroidPermission {
                    name: "android.permission.NFC".into(),
                },
            ],
            required_config_keys: vec![],
            doc: "NDEF tag scanning and writing.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Android],
            targets: vec![
                supported(Target::Ios, "CoreNfcNdefProvider"),
                supported(Target::Android, "AndroidNfcAdapterProvider"),
                refused(Target::Macos, "macOS does not expose CoreNFC."),
                refused(Target::Tvos, "tvOS does not include an NFC radio."),
                refused(
                    Target::Web,
                    "Web NFC is not broadly available across browsers.",
                ),
                refused(
                    Target::Linux,
                    "Desktop Linux does not provide a standard NFC tag API.",
                ),
                refused(
                    Target::Windows,
                    "Desktop Windows does not provide a standard NFC tag API.",
                ),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            op("readTag", "Read an NDEF message from a presented NFC tag."),
            op(
                "writeTag",
                "Write an NDEF message to a tag, refusing immediately when radio is off.",
            ),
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
        slice: "ndef".into(),
        affinity: ExecutionAffinity::Pool,
        sync_from_owner: false,
        args: vec![],
        result: TypeRef::Bytes {
            max_bytes: Some(MAX_NDEF_BYTES as u32),
        },
        errors: vec!["RadioOff".into(), "MalformedNdef".into()],
        resources: vec![],
        coordinators: vec![],
        contention: ContentionPolicy::Busy,
        retain_lease_across_callbacks: false,
        callbacks: vec![],
        durable: None,
        grants: vec![],
        requires_user_activation: true,
        requires_foreground: true,
        doc: doc.into(),
    }
}

#[derive(Default)]
pub struct NfcReducer;

impl L1Reducer for NfcReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "radioOn": true, "writes": 0 }),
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
        match input {
            ReducerInput::Stimulus { payload, .. } => {
                if let Some(on) = payload.get("radioOn").and_then(Json::as_bool) {
                    next.session["radioOn"] = json!(on);
                }
                (next, vec![])
            }
            ReducerInput::Call {
                request_id,
                operation,
                ..
            } if operation == "writeTag" => {
                if !state.session["radioOn"].as_bool().unwrap_or(false) {
                    return (
                        next,
                        vec![ReducerEffect::Reply {
                            request_id: *request_id,
                            result: Err("RadioOff".into()),
                        }],
                    );
                }
                let n = next.session["writes"].as_u64().unwrap_or(0) + 1;
                next.session["writes"] = json!(n);
                (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!([])),
                    }],
                )
            }
            _ => (next, vec![]),
        }
    }
}
