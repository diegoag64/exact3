//! LLP 1193 D1 bridge wiring `exact-trust` root rotation, atomic root-state
//! persistence, timestamp freshness, and targets binding into `exact-toolchain`.
use crate::local::{directory, read_confined_optional};
use crate::release::{staged_file, sync_after_replace, ReleaseHead};
use crate::{io, refuse, Result};
use exact_trust::{
    verify_release, verify_root_chain, verify_root_self_signature, RingEd25519Verifier,
    TargetsMetadata, TrustState, VerifiedOutcome, VerifierPolicy, MAX_ROOT_STEPS, ROOT_LIMIT,
    TARGETS_LIMIT, TIMESTAMP_LIMIT,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, Permissions},
    os::unix::fs::PermissionsExt,
    path::Path,
};

pub const TRUST_STATE_REL: &str = ".exact/trust-state.json";
const TRUST_STATE_LIMIT: u64 = 32 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredTrustState {
    domain: String,
    channel: String,
    root_version: u64,
    root_text: String,
    timestamp_seq_floor: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    timestamp_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    timestamp_floor_keys: Option<Vec<String>>,
    targets_seq_floor: u64,
    targets_sha256: String,
    time_floor: u64,
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hex_decode_32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 || !crate::hex(s, 64) {
        return None;
    }
    let mut out = [0u8; 32];
    for (byte, pair) in out.iter_mut().zip(s.as_bytes().chunks_exact(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(out)
}

/// Explicit trust bootstrap / migration entry point: acquires the app directory
/// advisory lock, validates an authenticated root envelope, atomically persists
/// `.exact/trust-state.json`, and durably stamps `"toolchainTrustMigrated": true`
/// into `app.json` (when present) before releasing the lock.
pub fn bootstrap_trust(app_path: &Path, initial_root: &[u8], now: u64) -> Result<TrustState> {
    let lock = File::open(app_path).map_err(io)?;
    lock.lock().map_err(io)?;
    let meta = verify_root_self_signature(
        initial_root,
        Some(now),
        &RingEd25519Verifier,
        VerifierPolicy::default(),
    )
    .map_err(|e| {
        refuse(
            "toolchain.trust-refused",
            format!("initial trust root failed self-signature verification: {e}"),
        )
    })?;
    let state = TrustState {
        domain: meta.domain,
        channel: meta.channel,
        root_version: meta.version,
        root_bytes: initial_root.to_vec(),
        timestamp_seq_floor: 0,
        timestamp_sha256: None,
        timestamp_floor_keys: None,
        targets_seq_floor: 0,
        targets_sha256: [0u8; 32],
        time_floor: meta.issued_at.min(now),
    };
    verify_root_chain(
        &state,
        Some(now),
        &[],
        &RingEd25519Verifier,
        VerifierPolicy::default(),
    )
    .map_err(|e| {
        refuse(
            "toolchain.trust-refused",
            format!("initial trust root failed verification: {e}"),
        )
    })?;
    // Persist `.exact/trust-state.json` FIRST, then stamp `toolchainTrustMigrated` in `app.json`
    // so any crash before stamping still boots with trust-state present, and any deletion of
    // trust-state after stamping refuses legacy fallback.
    save_state(app_path, &state)?;
    let app_json = app_path.join("app.json");
    if let Some(raw) = read_confined_optional(
        &lock,
        Path::new("app.json"),
        1024 * 1024,
        "toolchain.app-invalid",
    )? {
        let metadata = fs::symlink_metadata(&app_json).map_err(io)?;
        let mut config: serde_json::Value = serde_json::from_slice(&raw)
            .map_err(|_| refuse("toolchain.app-invalid", "repair app.json: it is not JSON"))?;
        let obj = config
            .as_object_mut()
            .ok_or_else(|| refuse("toolchain.app-invalid", "repair app.json: expected object"))?;
        if obj.get("toolchainTrustMigrated").and_then(|v| v.as_bool()) != Some(true) {
            obj.insert(
                "toolchainTrustMigrated".into(),
                serde_json::Value::Bool(true),
            );
            let mut next = serde_json::to_vec_pretty(&config).map_err(io)?;
            next.push(b'\n');
            let stage = staged_file(app_path, &next, metadata.permissions())?;
            stage.persist(&app_json).map_err(io)?;
            sync_after_replace(&lock, "app.json")?;
        }
    }
    Ok(state)
}

/// Loads persisted `.exact/trust-state.json` confined beneath `app_dir`.
/// Returns `Ok(None)` ONLY on genuine `ENOENT`; permission errors, symlinks,
/// I/O errors, or malformed JSON fail closed with `Err(...)`.
pub fn load_state(app_dir: &File) -> Result<Option<TrustState>> {
    let Some(bytes) = read_confined_optional(
        app_dir,
        Path::new(TRUST_STATE_REL),
        TRUST_STATE_LIMIT,
        "toolchain.trust-state-invalid",
    )?
    else {
        return Ok(None);
    };
    let stored: StoredTrustState = serde_json::from_slice(&bytes).map_err(|_| {
        refuse(
            "toolchain.trust-state-invalid",
            "repair .exact/trust-state.json: malformed trust state JSON",
        )
    })?;
    let timestamp_sha256 = match stored.timestamp_sha256.as_deref() {
        Some(hex) => Some(hex_decode_32(hex).ok_or_else(|| {
            refuse(
                "toolchain.trust-state-invalid",
                "repair .exact/trust-state.json: invalid timestamp_sha256 hex",
            )
        })?),
        None => None,
    };
    let root_bytes = stored.root_text.into_bytes();
    // Missing `timestamp_floor_keys` (whether from a pre-patch state file or
    // epoch-history overflow) ALWAYS stays `None` (fail closed against resetting
    // `timestamp_seq_floor` on future root rotations, since pre-upgrade epoch
    // membership cannot be proven from only the current root).
    let timestamp_floor_keys = match stored.timestamp_floor_keys {
        Some(keys) => {
            if keys.len() > exact_trust::MAX_ROLE_KEYS * 4
                || (stored.timestamp_seq_floor > 0 && keys.is_empty())
                || keys.iter().any(|k| hex_decode_32(k).is_none())
            {
                return Err(refuse(
                    "toolchain.trust-state-invalid",
                    "repair .exact/trust-state.json: invalid timestamp_floor_keys",
                ));
            }
            Some(keys)
        }
        None => None,
    };
    let targets_sha256 = hex_decode_32(&stored.targets_sha256).ok_or_else(|| {
        refuse(
            "toolchain.trust-state-invalid",
            "repair .exact/trust-state.json: invalid targets_sha256 hex",
        )
    })?;
    Ok(Some(TrustState {
        domain: stored.domain,
        channel: stored.channel,
        root_version: stored.root_version,
        root_bytes,
        timestamp_seq_floor: stored.timestamp_seq_floor,
        timestamp_sha256,
        timestamp_floor_keys,
        targets_seq_floor: stored.targets_seq_floor,
        targets_sha256,
        time_floor: stored.time_floor,
    }))
}

/// Atomically persists `state` into `<app_path>/.exact/trust-state.json` via
/// write + fsync + rename + directory fsync.
pub fn save_state(app_path: &Path, state: &TrustState) -> Result<()> {
    let exact_dir = app_path.join(".exact");
    fs::create_dir_all(&exact_dir).map_err(io)?;
    let dir_fd = directory(rustix::fs::CWD, &exact_dir)?;
    let root_text = String::from_utf8(state.root_bytes.clone()).map_err(|_| {
        refuse(
            "toolchain.trust-state-invalid",
            "root envelope must be UTF-8",
        )
    })?;
    let stored = StoredTrustState {
        domain: state.domain.clone(),
        channel: state.channel.clone(),
        root_version: state.root_version,
        root_text,
        timestamp_seq_floor: state.timestamp_seq_floor,
        timestamp_sha256: state.timestamp_sha256.map(|h| hex_encode(&h)),
        timestamp_floor_keys: state.timestamp_floor_keys.clone(),
        targets_seq_floor: state.targets_seq_floor,
        targets_sha256: hex_encode(&state.targets_sha256),
        time_floor: state.time_floor,
    };
    let mut bytes = serde_json::to_vec_pretty(&stored).map_err(io)?;
    bytes.push(b'\n');
    let stage = staged_file(&exact_dir, &bytes, Permissions::from_mode(0o600))?;
    stage
        .persist(exact_dir.join("trust-state.json"))
        .map_err(io)?;
    sync_after_replace(&dir_fd, TRUST_STATE_REL)
}

/// Two-stage LLP 1193 D1 update verification with mandatory atomic root-state
/// persistence BEFORE timestamp and targets verification (and on partial root
/// chain failure) so revoked keys cannot survive a later metadata refusal.
pub fn verify_and_persist_update(
    app_path: &Path,
    current: &TrustState,
    now: Option<u64>,
    root_chain: &[&[u8]],
    timestamp_bytes: Option<&[u8]>,
    targets_bytes: &[u8],
) -> Result<VerifiedOutcome> {
    let verified_root = match verify_root_chain(
        current,
        now,
        root_chain,
        &RingEd25519Verifier,
        VerifierPolicy::default(),
    ) {
        Ok(vr) => {
            if vr.rotated {
                // Persist (root.N, time_floor') atomically BEFORE judging timestamp/targets.
                save_state(app_path, &vr.next_state)?;
            }
            vr
        }
        Err(err) => {
            if let Some(prefix_state) = err.rotated_root.as_deref() {
                save_state(app_path, prefix_state)?;
            }
            return Err(refuse(
                "toolchain.trust-refused",
                format!("root verification failed: {}", err.error),
            ));
        }
    };

    let outcome = verify_release(
        &verified_root,
        now,
        timestamp_bytes,
        targets_bytes,
        &RingEd25519Verifier,
        VerifierPolicy::default(),
    )
    .map_err(|e| {
        refuse(
            "toolchain.trust-refused",
            format!("release trust verification failed: {e}"),
        )
    })?;

    save_state(app_path, &outcome.next_state)?;
    Ok(outcome)
}

/// Verifies that the legacy bridge `ReleaseHead` matches the authenticated
/// `TargetsMetadata` on every pinned field including `core_sha256`.
pub fn verify_head_against_targets(head: &ReleaseHead, targets: &TargetsMetadata) -> Result<()> {
    let record_hex = hex_encode(&targets.manifest_sha256);
    let core_ok = targets
        .core_sha256
        .is_some_and(|c| hex_encode(&c) == head.core_sha256);
    if targets.sequence != head.sequence
        || targets.commit != head.commit
        || targets.target != head.target
        || record_hex != head.record_sha256
        || !core_ok
    {
        return Err(refuse(
            "toolchain.trust-head-mismatch",
            "origin head.json disagrees with signed trust targets metadata",
        ));
    }
    Ok(())
}

/// Verified trust artifacts held across archive download so the final activation
/// lock can re-verify against the latest on-disk trust state before activating.
pub(crate) struct PreparedTrustUpdate {
    pub(crate) timestamp: Option<Vec<u8>>,
    pub(crate) targets: Vec<u8>,
    pub(crate) outcome: VerifiedOutcome,
}

/// Stage 1+2 live verification under the initial app lock:
/// 1. Refuses legacy fallback if `trust_migrated` is true and `.exact/trust-state.json`
///    is missing (or if loading trust state hits any non-ENOENT error).
/// 2. Fetches, verifies, and atomically persists any root rotations (`trust/root.<v>.txt`)
///    BEFORE requesting `timestamp.txt` or `targets.txt`.
/// 3. Fetches and verifies `timestamp.txt` + `targets.txt` against the persisted root
///    and cross-checks against `ReleaseHead`, returning `PreparedTrustUpdate` without
///    advancing `targets_seq_floor` until activation commits (or `check` persists).
pub(crate) fn verify_origin_prepare(
    app_dir: &File,
    app_path: &Path,
    origin: &crate::fetch::Origin<'_>,
    head: &ReleaseHead,
    now: u64,
    trust_migrated: bool,
) -> Result<Option<PreparedTrustUpdate>> {
    let state = match load_state(app_dir)? {
        Some(s) => s,
        None if trust_migrated => {
            return Err(refuse(
                "toolchain.trust-downgrade",
                "app is trust-migrated but .exact/trust-state.json is missing; legacy fallback is forbidden",
            ));
        }
        None => return Ok(None),
    };

    // PHASE 1: Fetch, authenticate, and durably persist root rotations FIRST
    // before requesting timestamp or targets metadata. If a later root fetch fails
    // (e.g. root.2.txt succeeded and root.3.txt returned HTTP 500), verify and
    // durably persist the authenticated prefix BEFORE returning the fetch error so
    // revocations already downloaded cannot be lost.
    let mut root_chain_owned: Vec<Vec<u8>> = Vec::new();
    let mut root_fetch_err: Option<crate::Refusal> = None;
    for step in 1..=(MAX_ROOT_STEPS as u64) {
        let Some(ver) = state.root_version.checked_add(step) else {
            break;
        };
        let name = format!("root.{ver}.txt");
        match origin.optional_trust(&name, ROOT_LIMIT as u64) {
            Ok(Some(bytes)) => root_chain_owned.push(bytes),
            Ok(None) => break,
            Err(err) => {
                root_fetch_err = Some(err);
                break;
            }
        }
    }
    let root_refs: Vec<&[u8]> = root_chain_owned.iter().map(Vec::as_slice).collect();
    let verified_root = match verify_root_chain(
        &state,
        Some(now),
        &root_refs,
        &RingEd25519Verifier,
        VerifierPolicy::default(),
    ) {
        Ok(vr) => {
            if vr.rotated {
                save_state(app_path, &vr.next_state)?;
            }
            if let Some(err) = root_fetch_err {
                return Err(err);
            }
            vr
        }
        Err(err) => {
            if let Some(prefix_state) = err.rotated_root.as_deref() {
                save_state(app_path, prefix_state)?;
            }
            return Err(refuse(
                "toolchain.trust-refused",
                format!("root verification failed: {}", err.error),
            ));
        }
    };

    // PHASE 2: Only after authenticated roots are durable on disk, fetch and verify
    // timestamp and targets metadata.
    let timestamp = origin.optional_trust("timestamp.txt", TIMESTAMP_LIMIT as u64)?;
    let targets = origin
        .optional_trust("targets.txt", TARGETS_LIMIT as u64)?
        .ok_or_else(|| {
            refuse(
                "toolchain.trust-downgrade",
                "origin omitted trust/targets.txt for a trust-migrated app; legacy fallback is forbidden",
            )
        })?;
    let outcome = verify_release(
        &verified_root,
        Some(now),
        timestamp.as_deref(),
        &targets,
        &RingEd25519Verifier,
        VerifierPolicy::default(),
    )
    .map_err(|e| {
        refuse(
            "toolchain.trust-refused",
            format!("release trust verification failed: {e}"),
        )
    })?;
    verify_head_against_targets(head, &outcome.targets)?;

    Ok(Some(PreparedTrustUpdate {
        timestamp,
        targets,
        outcome,
    }))
}

/// Re-verifies a prepared candidate against the CURRENT persisted `.exact/trust-state.json`
/// under the final activation lock so a concurrent root revocation or floor advance
/// cannot be bypassed during activation, then atomically persists the updated trust state.
pub(crate) fn confirm_and_persist_activation(
    app_dir: &File,
    app_path: &Path,
    prepared: &PreparedTrustUpdate,
    now: u64,
) -> Result<()> {
    let current = load_state(app_dir)?.ok_or_else(|| {
        refuse(
            "toolchain.trust-downgrade",
            "trust state vanished before activation; refusing update",
        )
    })?;
    let verified_root = verify_root_chain(
        &current,
        Some(now),
        &[],
        &RingEd25519Verifier,
        VerifierPolicy::default(),
    )
    .map_err(|e| {
        refuse(
            "toolchain.trust-refused",
            format!("activation root re-verification failed: {}", e.error),
        )
    })?;
    let outcome = verify_release(
        &verified_root,
        Some(now),
        prepared.timestamp.as_deref(),
        &prepared.targets,
        &RingEd25519Verifier,
        VerifierPolicy::default(),
    )
    .map_err(|e| {
        refuse(
            "toolchain.trust-refused",
            format!("activation trust re-verification failed: {e}"),
        )
    })?;
    save_state(app_path, &outcome.next_state)
}
