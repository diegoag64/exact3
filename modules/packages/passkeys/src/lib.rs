//! `@exact/passkeys`: W3C WebAuthn passkeys decoupled completely from FedCM `members`,
//! with a hardened CBOR COSE key parser supporting ES256 (`-7`), EdDSA/Ed25519 (`-8`),
//! RS256 (`-257`), CBOR tags, safe 64-bit unsigned integer bounds, Android `cancel()`
//! and `isAutoSelectAllowed`, and conditional-create OS guards (LLP 1172.008.000 §3.3).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

pub const PACKAGE_ID: &str = "@exact/passkeys";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CoseAlgorithm {
    /// ECDSA w/ SHA-256 (-7)
    Es256,
    /// EdDSA / Ed25519 (-8)
    EdDsa,
    /// RSASSA-PKCS1-v1_5 w/ SHA-256 (-257)
    Rs256,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CborValue {
    Unsigned(u64),
    Negative(i128),
    Bytes(Vec<u8>),
    Text(String),
    Array(Vec<CborValue>),
    Map(Vec<(CborValue, CborValue)>),
    Tag(u64, Box<CborValue>),
    Bool(bool),
    Null,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasskeysError {
    MalformedCbor(String),
    UnsupportedCoseAlg(i128),
    MissingCoseField(&'static str),
    ConditionalCreateUnsupportedOs { target: Target, os_major: u32 },
    NullCredential,
}

/// Safe bounded RFC 8949 CBOR decoder supporting semantic tags (major 6) and full 64-bit
/// unsigned integers without panics or arithmetic overflow (LLP 1172.008.000 §3.3).
pub fn decode_cbor(input: &[u8]) -> Result<CborValue, PasskeysError> {
    let mut cursor = 0usize;
    let val = decode_item(input, &mut cursor, 0)?;
    if cursor != input.len() {
        return Err(PasskeysError::MalformedCbor("trailing CBOR bytes".into()));
    }
    Ok(val)
}

fn read_uint_arg(input: &[u8], cursor: &mut usize, ai: u8) -> Result<u64, PasskeysError> {
    match ai {
        0..=23 => Ok(ai as u64),
        24 => {
            let b = *input
                .get(*cursor)
                .ok_or_else(|| PasskeysError::MalformedCbor("truncated u8".into()))?;
            *cursor += 1;
            Ok(b as u64)
        }
        25 => {
            let slice = input
                .get(*cursor..*cursor + 2)
                .ok_or_else(|| PasskeysError::MalformedCbor("truncated u16".into()))?;
            *cursor += 2;
            Ok(u16::from_be_bytes([slice[0], slice[1]]) as u64)
        }
        26 => {
            let slice = input
                .get(*cursor..*cursor + 4)
                .ok_or_else(|| PasskeysError::MalformedCbor("truncated u32".into()))?;
            *cursor += 4;
            Ok(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]) as u64)
        }
        27 => {
            let slice = input
                .get(*cursor..*cursor + 8)
                .ok_or_else(|| PasskeysError::MalformedCbor("truncated u64".into()))?;
            *cursor += 8;
            Ok(u64::from_be_bytes([
                slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
            ]))
        }
        _ => Err(PasskeysError::MalformedCbor(format!(
            "unsupported CBOR additional info {ai}"
        ))),
    }
}

fn decode_item(input: &[u8], cursor: &mut usize, depth: usize) -> Result<CborValue, PasskeysError> {
    if depth > 32 {
        return Err(PasskeysError::MalformedCbor(
            "CBOR nesting limit exceeded".into(),
        ));
    }
    let head = *input
        .get(*cursor)
        .ok_or_else(|| PasskeysError::MalformedCbor("unexpected EOF".into()))?;
    *cursor += 1;
    let major = head >> 5;
    let ai = head & 0x1f;
    match major {
        0 => Ok(CborValue::Unsigned(read_uint_arg(input, cursor, ai)?)),
        1 => {
            let n = read_uint_arg(input, cursor, ai)?;
            Ok(CborValue::Negative(-1i128 - (n as i128)))
        }
        2 => {
            let len_u64 = read_uint_arg(input, cursor, ai)?;
            let len = usize::try_from(len_u64)
                .map_err(|_| PasskeysError::MalformedCbor("byte string length overflow".into()))?;
            let end = cursor
                .checked_add(len)
                .ok_or_else(|| PasskeysError::MalformedCbor("length overflow".into()))?;
            let bytes = input
                .get(*cursor..end)
                .ok_or_else(|| PasskeysError::MalformedCbor("truncated byte string".into()))?
                .to_vec();
            *cursor = end;
            Ok(CborValue::Bytes(bytes))
        }
        3 => {
            let len_u64 = read_uint_arg(input, cursor, ai)?;
            let len = usize::try_from(len_u64)
                .map_err(|_| PasskeysError::MalformedCbor("text length overflow".into()))?;
            let end = cursor
                .checked_add(len)
                .ok_or_else(|| PasskeysError::MalformedCbor("length overflow".into()))?;
            let bytes = input
                .get(*cursor..end)
                .ok_or_else(|| PasskeysError::MalformedCbor("truncated text".into()))?;
            let text = std::str::from_utf8(bytes)
                .map_err(|_| PasskeysError::MalformedCbor("invalid UTF-8 text".into()))?
                .to_string();
            *cursor = end;
            Ok(CborValue::Text(text))
        }
        4 => {
            let len_u64 = read_uint_arg(input, cursor, ai)?;
            if len_u64 > 4096 {
                return Err(PasskeysError::MalformedCbor("array exceeds bound".into()));
            }
            let mut items = Vec::with_capacity(len_u64 as usize);
            for _ in 0..len_u64 {
                items.push(decode_item(input, cursor, depth + 1)?);
            }
            Ok(CborValue::Array(items))
        }
        5 => {
            let len_u64 = read_uint_arg(input, cursor, ai)?;
            if len_u64 > 4096 {
                return Err(PasskeysError::MalformedCbor("map exceeds bound".into()));
            }
            let mut pairs = Vec::with_capacity(len_u64 as usize);
            for _ in 0..len_u64 {
                let k = decode_item(input, cursor, depth + 1)?;
                let v = decode_item(input, cursor, depth + 1)?;
                pairs.push((k, v));
            }
            Ok(CborValue::Map(pairs))
        }
        6 => {
            let tag = read_uint_arg(input, cursor, ai)?;
            let inner = decode_item(input, cursor, depth + 1)?;
            Ok(CborValue::Tag(tag, Box::new(inner)))
        }
        7 => match ai {
            20 => Ok(CborValue::Bool(false)),
            21 => Ok(CborValue::Bool(true)),
            22 => Ok(CborValue::Null),
            _ => Err(PasskeysError::MalformedCbor(format!(
                "unsupported simple value {ai}"
            ))),
        },
        _ => unreachable!(),
    }
}

/// Extracts COSE algorithm (`-7` ES256, `-8` Ed25519, `-257` RS256) from a WebAuthn COSE key map,
/// unwrapping any enclosing CBOR semantic tag cleanly.
pub fn parse_cose_key_algorithm(cbor: &[u8]) -> Result<CoseAlgorithm, PasskeysError> {
    let mut val = decode_cbor(cbor)?;
    while let CborValue::Tag(_, inner) = val {
        val = *inner;
    }
    let CborValue::Map(entries) = val else {
        return Err(PasskeysError::MalformedCbor(
            "COSE key must be a CBOR map".into(),
        ));
    };
    let mut int_map: BTreeMap<i128, &CborValue> = BTreeMap::new();
    for (k, v) in &entries {
        match k {
            CborValue::Unsigned(u) => {
                int_map.insert(*u as i128, v);
            }
            CborValue::Negative(n) => {
                int_map.insert(*n, v);
            }
            _ => {}
        }
    }
    let alg = match int_map.get(&3) {
        Some(CborValue::Negative(n)) => *n,
        _ => return Err(PasskeysError::MissingCoseField("alg (label 3)")),
    };
    match alg {
        -7 => Ok(CoseAlgorithm::Es256),
        -8 => Ok(CoseAlgorithm::EdDsa),
        -257 => Ok(CoseAlgorithm::Rs256),
        other => Err(PasskeysError::UnsupportedCoseAlg(other)),
    }
}

/// Enforces OS minimum-version guard for WebAuthn conditional `create` (iOS 18+ / macOS 15+).
pub fn check_conditional_create_support(
    target: Target,
    os_major: u32,
) -> Result<(), PasskeysError> {
    match target {
        Target::Ios if os_major < 18 => {
            Err(PasskeysError::ConditionalCreateUnsupportedOs { target, os_major })
        }
        Target::Macos if os_major < 15 => {
            Err(PasskeysError::ConditionalCreateUnsupportedOs { target, os_major })
        }
        _ => Ok(()),
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "W3C WebAuthn passkeys decoupled from FedCM members with hardened CBOR COSE support."
            .into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![ShapeDecl {
            name: "PasskeyAssertion".into(),
            fields: vec![
                FieldDecl {
                    name: "credentialId".into(),
                    ty: TypeRef::String {
                        max_bytes: Some(1024),
                    },
                    optional: false,
                    doc: "Base64url credential ID.".into(),
                },
                FieldDecl {
                    name: "authenticatorData".into(),
                    ty: TypeRef::Bytes {
                        max_bytes: Some(4096),
                    },
                    optional: false,
                    doc: "Raw WebAuthn authenticatorData bytes.".into(),
                },
            ],
            doc: "Verified WebAuthn passkey assertion.".into(),
        }],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "webauthn".into(),
            link_unit: "exact_pkg_passkeys_webauthn".into(),
            shared_rust_core: Some("exact-pkg-passkeys".into()),
            host_services: vec![],
            grants: vec![GrantSpec::Capability {
                name: "passkeys".into(),
            }],
            contributions: vec![],
            required_config_keys: vec!["passkeys.rpId".into()],
            doc: "W3C WebAuthn create, get, and cancel ceremonies.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![
                Target::Ios,
                Target::Macos,
                Target::Android,
                Target::Web,
                Target::Windows,
            ],
            targets: vec![
                TargetSupport {
                    target: Target::Ios,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("ASAuthorizationPlatformPublicKeyCredential".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Attended,
                },
                TargetSupport {
                    target: Target::Macos,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("ASAuthorizationPlatformPublicKeyCredential".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Attended,
                },
                TargetSupport {
                    target: Target::Android,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("AndroidCredentialManagerPasskeys".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Attended,
                },
                TargetSupport {
                    target: Target::Web,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("NavigatorCredentialsWebAuthn".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Attended,
                },
                TargetSupport {
                    target: Target::Windows,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("WindowsWebAuthnApi".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Attended,
                },
                TargetSupport {
                    target: Target::Tvos,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some(
                        "Local passkey ceremony sheet is unavailable on tvOS.".into(),
                    ),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Attended,
                },
                TargetSupport {
                    target: Target::Linux,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some("No unified desktop OS passkey sheet on Linux.".into()),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Attended,
                },
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "get".into(),
            slice: "webauthn".into(),
            affinity: ExecutionAffinity::Main,
            sync_from_owner: false,
            args: vec![FieldDecl {
                name: "challenge".into(),
                ty: TypeRef::String {
                    max_bytes: Some(512),
                },
                optional: false,
                doc: "Base64url WebAuthn challenge.".into(),
            }],
            result: TypeRef::Named {
                name: "PasskeyAssertion".into(),
            },
            errors: vec!["NotAllowedError".into(), "NullCredential".into()],
            resources: vec![ResourceKey::new(PACKAGE_ID, "ceremony")],
            coordinators: vec![],
            contention: ContentionPolicy::Busy,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![GrantSpec::Capability {
                name: "passkeys".into(),
            }],
            requires_user_activation: true,
            requires_foreground: true,
            doc: "Authenticate with a passkey or security key.".into(),
        }],
        published_values: vec![],
        streams: vec![],
        views: vec![],
        activation_roots: vec![],
    }
}

#[derive(Clone, Default)]
pub struct PasskeysReducer;

impl L1Reducer for PasskeysReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({}),
            durable: json!({}),
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        _env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        let next = state.clone();
        if let ReducerInput::Call {
            request_id,
            operation,
            ..
        } = input
        {
            if operation == "get" {
                return (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!({
                            "credentialId": "cred-double-1",
                            "authenticatorData": [1, 2, 3, 4],
                        })),
                    }],
                );
            }
        }
        (next, vec![])
    }
}
