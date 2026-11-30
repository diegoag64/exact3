//! `@exact/desktop-update`: Full-binary desktop shell auto-updater bound strictly to
//! `1172.008.000/desktop-update-trust`, LLP 1172.014 E4/E5/E7, and LLP 1197 D6
//! (LLP 1172.008.000 §3.4).
//!
//! Enforces three mandatory invariants:
//! 1. Admitted ONLY under `DistributionProfile::Direct` (`allowed_profiles = [Direct]`);
//!    refused at build time under App Store, Play, Enterprise, AppDrop, Microsoft Store,
//!    and Flatpak profiles.
//! 2. Verifies Exact's authoritative outer Ed25519 signed update descriptor (90-day trust
//!    document window, short-lived freshness timestamp, key rotation, monotonic sequence
//!    anti-rollback floor, and artifact SHA-256 digest) BEFORE downloading or handing off
//!    to Sparkle 2 (macOS), `%LOCALAPPDATA%` side-by-side Restart Manager applier (Windows),
//!    or AppImage applier (Linux).
//! 3. Refuses rollback/demotion to any fallback binary that cannot read the persisted
//!    state schema version already written on disk (LLP 1172.014 E4, LLP 1197 D6).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use exact_subtle_crypto::ed25519_verify;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const PACKAGE_ID: &str = "@exact/desktop-update";
pub const TRUST_DOC_MAX_AGE_SECS: i64 = 90 * 86_400;
pub const DESCRIPTOR_FRESHNESS_SECS: i64 = 24 * 3_600;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustDocument {
    pub issued_at_secs: i64,
    pub expires_at_secs: i64,
    /// Rotatable active Ed25519 signing keys keyed by `key_id` (hex 64 chars = 32 bytes).
    pub signing_keys: BTreeMap<String, [u8; 32]>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateCompatibility {
    pub min_readable_state_version: u32,
    pub max_readable_state_version: u32,
    pub writes_state_version: u32,
}

impl StateCompatibility {
    pub fn can_read(&self, on_disk_version: u32) -> bool {
        on_disk_version >= self.min_readable_state_version
            && on_disk_version <= self.max_readable_state_version
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateDescriptor {
    pub channel: String,
    pub version: String,
    pub seq: u64,
    pub issued_at_secs: i64,
    pub artifact_url: String,
    pub artifact_sha256_hex: String,
    pub release_notes: String,
    pub state_compat: StateCompatibility,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedUpdateEnvelope {
    pub key_id: String,
    pub descriptor: UpdateDescriptor,
    /// 64-byte Ed25519 signature over `canonical_descriptor_bytes(&descriptor)`.
    pub signature: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DesktopUpdateError {
    ProfileRefused(DistributionProfile),
    TrustDocumentExpired,
    UnknownSigningKey(String),
    InvalidSignature,
    DescriptorStale {
        issued_at: i64,
        now: i64,
    },
    RollbackSequenceRefused {
        current_floor: u64,
        offered: u64,
    },
    ArtifactDigestMismatch,
    IncompatibleStateRollback {
        on_disk_version: u32,
        fallback_max: u32,
    },
}

pub fn canonical_descriptor_bytes(d: &UpdateDescriptor) -> Vec<u8> {
    let mut out = b"exact-desktop-update-v1\0".to_vec();
    out.extend_from_slice(
        serde_json::to_vec(d)
            .expect("UpdateDescriptor serialization is infallible")
            .as_slice(),
    );
    out
}

/// Authoritative outer trust, freshness, key-rotation, and anti-rollback verifier
/// (LLP 1172.014 E5, E7).
pub fn verify_update_envelope(
    profile: DistributionProfile,
    trust: &TrustDocument,
    envelope: &SignedUpdateEnvelope,
    current_seq_floor: u64,
    now_unix_secs: i64,
) -> Result<(), DesktopUpdateError> {
    if profile != DistributionProfile::Direct {
        return Err(DesktopUpdateError::ProfileRefused(profile));
    }
    if now_unix_secs > trust.expires_at_secs
        || trust.expires_at_secs - trust.issued_at_secs > TRUST_DOC_MAX_AGE_SECS
        || now_unix_secs < trust.issued_at_secs
    {
        return Err(DesktopUpdateError::TrustDocumentExpired);
    }
    let pubkey = trust
        .signing_keys
        .get(&envelope.key_id)
        .ok_or_else(|| DesktopUpdateError::UnknownSigningKey(envelope.key_id.clone()))?;
    let payload = canonical_descriptor_bytes(&envelope.descriptor);
    if !ed25519_verify(pubkey, &payload, &envelope.signature) {
        return Err(DesktopUpdateError::InvalidSignature);
    }
    let age = now_unix_secs.saturating_sub(envelope.descriptor.issued_at_secs);
    if !(-300..=DESCRIPTOR_FRESHNESS_SECS).contains(&age) {
        return Err(DesktopUpdateError::DescriptorStale {
            issued_at: envelope.descriptor.issued_at_secs,
            now: now_unix_secs,
        });
    }
    if envelope.descriptor.seq <= current_seq_floor {
        return Err(DesktopUpdateError::RollbackSequenceRefused {
            current_floor: current_seq_floor,
            offered: envelope.descriptor.seq,
        });
    }
    Ok(())
}

/// Verifies downloaded binary bytes match the signed descriptor's SHA-256 before handing
/// the artifact to Sparkle 2 / Windows `%LOCALAPPDATA%` applier / AppImage applier.
pub fn verify_downloaded_artifact(
    descriptor: &UpdateDescriptor,
    artifact_bytes: &[u8],
) -> Result<(), DesktopUpdateError> {
    let digest_hex: String = Sha256::digest(artifact_bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if digest_hex != descriptor.artifact_sha256_hex.to_ascii_lowercase() {
        return Err(DesktopUpdateError::ArtifactDigestMismatch);
    }
    Ok(())
}

/// Enforces LLP 1172.014 E4 and LLP 1197 D6: a fallback binary is eligible for rollback
/// or demotion ONLY when it can read the persisted state schema already on disk.
pub fn check_rollback_eligibility(
    fallback_compat: &StateCompatibility,
    on_disk_state_version: u32,
) -> Result<(), DesktopUpdateError> {
    if !fallback_compat.can_read(on_disk_state_version) {
        return Err(DesktopUpdateError::IncompatibleStateRollback {
            on_disk_version: on_disk_state_version,
            fallback_max: fallback_compat.max_readable_state_version,
        });
    }
    Ok(())
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Direct-profile desktop shell auto-updater gated by LLP 1172.014 E4, E5, and E7."
            .into(),
        allowed_profiles: vec![DistributionProfile::Direct],
        coordinators: vec![CoordinatorDecl {
            name: "desktop-updater".into(),
            policy: CoordinatorPolicy::ExclusiveLease,
        }],
        shapes: vec![ShapeDecl {
            name: "UpdateInfo".into(),
            fields: vec![
                FieldDecl {
                    name: "version".into(),
                    ty: TypeRef::String {
                        max_bytes: Some(64),
                    },
                    optional: false,
                    doc: "Target shell version.".into(),
                },
                FieldDecl {
                    name: "releaseNotes".into(),
                    ty: TypeRef::String {
                        max_bytes: Some(16384),
                    },
                    optional: false,
                    doc: "Release notes markdown.".into(),
                },
            ],
            doc: "Verified available desktop shell update.".into(),
        }],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "core".into(),
            link_unit: "exact_pkg_desktop_update_core".into(),
            shared_rust_core: Some("exact-pkg-desktop-update".into()),
            host_services: vec![],
            grants: vec![GrantSpec::Capability {
                name: "desktop.update".into(),
            }],
            contributions: vec![],
            required_config_keys: vec!["desktopUpdate.feedUrl".into()],
            doc: "Direct-distribution signed binary check, download, and state-safe relaunch."
                .into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Macos, Target::Windows, Target::Linux],
            targets: vec![
                TargetSupport {
                    target: Target::Macos,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("Sparkle2OverExactTrust".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Windows,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("SideBySideRestartManagerApplier".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Linux,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("SignedAppImageApplier".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Ios,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some(
                        "iOS distributes binary updates through App Store.".into(),
                    ),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Tvos,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some(
                        "tvOS distributes binary updates through App Store.".into(),
                    ),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Android,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some("Android uses @exact/store-update.".into()),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Web,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some("Web apps update via navigation.".into()),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            OperationDecl {
                name: "checkForUpdates".into(),
                slice: "core".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![],
                result: TypeRef::Option {
                    inner: Box::new(TypeRef::Named {
                        name: "UpdateInfo".into(),
                    }),
                },
                errors: vec![
                    "TrustDocumentExpired".into(),
                    "InvalidSignature".into(),
                    "RollbackSequenceRefused".into(),
                ],
                resources: vec![ResourceKey::new(PACKAGE_ID, "updater")],
                coordinators: vec!["desktop-updater".into()],
                contention: ContentionPolicy::Busy,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![GrantSpec::Capability {
                    name: "desktop.update".into(),
                }],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Verify outer signed update envelope and check for a newer shell binary."
                    .into(),
            },
            OperationDecl {
                name: "installAndRelaunch".into(),
                slice: "core".into(),
                affinity: ExecutionAffinity::Main,
                sync_from_owner: false,
                args: vec![],
                result: TypeRef::Unit,
                errors: vec!["ArtifactDigestMismatch".into()],
                resources: vec![ResourceKey::new(PACKAGE_ID, "updater")],
                coordinators: vec!["desktop-updater".into()],
                contention: ContentionPolicy::Busy,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![GrantSpec::Capability {
                    name: "desktop.update".into(),
                }],
                requires_user_activation: true,
                requires_foreground: true,
                doc: "Apply verified desktop shell binary and relaunch cleanly.".into(),
            },
        ],
        published_values: vec![],
        streams: vec![StreamDecl {
            name: "downloadProgress".into(),
            slice: "core".into(),
            item: TypeRef::Float {
                min: Some(0.0),
                max: Some(1.0),
            },
            contract: StreamContract::LatestValue { window_ms: 100 },
            grants: vec![GrantSpec::Capability {
                name: "desktop.update".into(),
            }],
            doc: "Coalesced update download progress fraction.".into(),
        }],
        views: vec![],
        activation_roots: vec![],
    }
}

#[derive(Clone, Default)]
pub struct DesktopUpdateReducer;

impl L1Reducer for DesktopUpdateReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "available": null }),
            durable: json!({ "seqFloor": 1 }),
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        _env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        let next = state.clone();
        match input {
            ReducerInput::Call {
                request_id,
                operation,
                ..
            } if operation == "checkForUpdates" => (
                next,
                vec![ReducerEffect::Reply {
                    request_id: *request_id,
                    result: Ok(state.session["available"].clone()),
                }],
            ),
            ReducerInput::Call {
                request_id,
                operation,
                ..
            } if operation == "installAndRelaunch" => (
                next,
                vec![ReducerEffect::Reply {
                    request_id: *request_id,
                    result: Ok(Json::Null),
                }],
            ),
            _ => (next, vec![]),
        }
    }
}
