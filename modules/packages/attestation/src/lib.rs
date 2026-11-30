//! `@exact/attestation`: Apple App Attest and Android Play Integrity nonce-bound
//! device/app integrity assertions with zero embedded simulator types
//! (LLP 1172.008.000 §2, §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const PACKAGE_ID: &str = "@exact/attestation";
pub const MIN_NONCE_BYTES: usize = 16;
pub const MAX_NONCE_BYTES: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttestationRequest {
    pub nonce: Vec<u8>,
    pub cloud_project_number: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttestationError {
    NonceTooShort(usize),
    NonceTooLong(usize),
    MissingCloudProjectNumber,
}

/// Validates an App Attest / Play Integrity request before invoking platform security APIs.
pub fn validate_request(req: &AttestationRequest, target: Target) -> Result<(), AttestationError> {
    if req.nonce.len() < MIN_NONCE_BYTES {
        return Err(AttestationError::NonceTooShort(req.nonce.len()));
    }
    if req.nonce.len() > MAX_NONCE_BYTES {
        return Err(AttestationError::NonceTooLong(req.nonce.len()));
    }
    if target == Target::Android && req.cloud_project_number.is_none() {
        return Err(AttestationError::MissingCloudProjectNumber);
    }
    Ok(())
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Hardware-backed App Attest and Play Integrity assertions.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "attest".into(),
            link_unit: "exact_pkg_attestation_core".into(),
            shared_rust_core: Some("exact-pkg-attestation".into()),
            host_services: vec![],
            grants: vec![],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Nonce-bound device and app integrity assertions.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Macos, Target::Android],
            targets: vec![
                supported(Target::Ios, "DCAppAttestServiceProvider"),
                supported(Target::Macos, "DCAppAttestServiceProvider"),
                supported(Target::Android, "PlayIntegrityProvider"),
                refused(Target::Tvos, "tvOS does not expose App Attest."),
                refused(
                    Target::Web,
                    "Web browsers do not provide hardware app attestation.",
                ),
                refused(
                    Target::Linux,
                    "Desktop Linux lacks a unified app attestation service.",
                ),
                refused(
                    Target::Windows,
                    "Desktop Windows lacks a unified app attestation service.",
                ),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            op(
                "generateKey",
                "Generate a hardware-backed attestation key id.",
            ),
            op(
                "attestKey",
                "Attest a generated key bound to a server nonce.",
            ),
            op(
                "assertPayload",
                "Sign a client request assertion bound to a nonce.",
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
        receipt_class: ReceiptClass::Attended,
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
        receipt_class: ReceiptClass::Attended,
    }
}

fn op(name: &str, doc: &str) -> OperationDecl {
    OperationDecl {
        name: name.into(),
        slice: "attest".into(),
        affinity: ExecutionAffinity::Pool,
        sync_from_owner: false,
        args: vec![],
        result: TypeRef::String { max_bytes: None },
        errors: vec!["NonceTooShort".into(), "NonceTooLong".into()],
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
pub struct AttestationReducer;

impl L1Reducer for AttestationReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "keySeq": 0 }),
            durable: json!({ "keys": [] }),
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
                "generateKey" => {
                    let seq = next.session["keySeq"].as_u64().unwrap_or(0) + 1;
                    next.session["keySeq"] = json!(seq);
                    let key_id = format!("attest-key-{seq}");
                    if let Some(arr) = next.durable["keys"].as_array_mut() {
                        arr.push(json!(key_id));
                    }
                    return (
                        next,
                        vec![ReducerEffect::Reply {
                            request_id: *request_id,
                            result: Ok(json!(key_id)),
                        }],
                    );
                }
                "attestKey" | "assertPayload" => {
                    return (
                        next,
                        vec![ReducerEffect::Reply {
                            request_id: *request_id,
                            result: Ok(json!("double-attestation-token")),
                        }],
                    );
                }
                _ => {}
            }
        }
        (next, vec![])
    }
}
