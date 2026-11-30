//! Signer-local durable trust high-water floor (`<key>.trust`) binding
//! origin trust checkpoints to the publisher's locked signer directory so
//! an origin rollback or predecessor-checkpoint restore cannot regress
//! `root_version`, `targets_seq`, `timestamp_seq_floor`, or `time_floor`
//! (LLP 1193 S2).
use super::{io, refusal};
use exact_toolchain::local::read_confined_optional;
use exact_toolchain::release::{signature_hex, staged_file, sync_after_replace};
use exact_toolchain::trust_publish::{
    format_checkpoint_payload, parse_checkpoint_with_header, OriginCheckpoint, CHECKPOINT_LIMIT,
};
use exact_toolchain::Result;
use ring::signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey, ED25519};
use std::{
    fs::{File, Permissions},
    os::unix::fs::PermissionsExt,
    path::Path,
};

const SIGNER_FLOOR_HEADER: &str = "exact-trust-v1-signer:floor";

pub(super) struct TrustLedger {
    floor: Option<OriginCheckpoint>,
    raw: Option<Vec<u8>>,
}

impl TrustLedger {
    /// Loads `<key>.trust` relative to the locked signer directory using `O_NOFOLLOW`
    /// and a strict `CHECKPOINT_LIMIT` read cap on the opened descriptor.
    pub(super) fn load(home: &File, name: &Path, trusted: &[u8; 32]) -> Result<Self> {
        let invalid = || {
            refusal(
                "toolchain.ledger-invalid",
                "restore the signer trust floor from its trusted backup",
            )
        };
        let Some(bytes) = read_confined_optional(
            home,
            name,
            CHECKPOINT_LIMIT as u64,
            "toolchain.ledger-invalid",
        )
        .map_err(|_| invalid())?
        else {
            return Ok(Self {
                floor: None,
                raw: None,
            });
        };
        let floor = verify_signer_floor(&bytes, trusted).map_err(|_| invalid())?;
        Ok(Self {
            floor: Some(floor),
            raw: Some(bytes),
        })
    }

    pub(super) fn floor(&self) -> Option<&OriginCheckpoint> {
        self.floor.as_ref()
    }

    pub(super) fn raw_bytes(&self) -> Option<&[u8]> {
        self.raw.as_deref()
    }

    pub(super) fn commit(
        &mut self,
        path: &Path,
        home: &File,
        key: &Ed25519KeyPair,
        trusted: &[u8; 32],
        next: &OriginCheckpoint,
    ) -> Result<()> {
        if let Some(prev) = &self.floor {
            if prev.domain != next.domain || prev.channel != next.channel {
                return Err(refusal(
                    "toolchain.trust-refused",
                    "signer trust floor domain/channel mismatch",
                ));
            }
            if next.root_version < prev.root_version {
                return Err(refusal(
                    "toolchain.trust-refused",
                    format!(
                        "refusing signer root_version rollback from v{} to v{}",
                        prev.root_version, next.root_version
                    ),
                ));
            }
            if next.root_version == prev.root_version && next.root_sha256 != prev.root_sha256 {
                return Err(refusal(
                    "toolchain.immutable-conflict",
                    format!(
                        "refusing signer root equivocation at version v{}",
                        next.root_version
                    ),
                ));
            }
            if next.targets_seq < prev.targets_seq {
                return Err(refusal(
                    "toolchain.trust-refused",
                    format!(
                        "refusing signer targets_seq rollback from {} to {}",
                        prev.targets_seq, next.targets_seq
                    ),
                ));
            }
            if next.targets_seq == prev.targets_seq && next.targets_sha256 != prev.targets_sha256 {
                return Err(refusal(
                    "toolchain.immutable-conflict",
                    format!(
                        "refusing signer targets equivocation at seq {}",
                        next.targets_seq
                    ),
                ));
            }
            if next.timestamp_seq_floor < prev.timestamp_seq_floor {
                return Err(refusal(
                    "toolchain.trust-refused",
                    format!(
                        "refusing signer timestamp_seq_floor rollback from {} to {}",
                        prev.timestamp_seq_floor, next.timestamp_seq_floor
                    ),
                ));
            }
            if next.timestamp_seq_floor == prev.timestamp_seq_floor {
                if let (Some(a), Some(b)) = (prev.timestamp_sha256, next.timestamp_sha256) {
                    if a != b {
                        return Err(refusal(
                            "toolchain.immutable-conflict",
                            format!(
                                "refusing signer timestamp equivocation at seq {}",
                                next.timestamp_seq_floor
                            ),
                        ));
                    }
                }
            }
            if next.time_floor < prev.time_floor {
                return Err(refusal(
                    "toolchain.trust-refused",
                    format!(
                        "refusing signer time_floor rollback from {} to {}",
                        prev.time_floor, next.time_floor
                    ),
                ));
            }
        }
        let bytes = sign_signer_floor(next, key, trusted)?;
        let parent = path
            .parent()
            .ok_or_else(|| io("signer trust floor needs a directory"))?;
        staged_file(parent, &bytes, Permissions::from_mode(0o600))?
            .persist(path)
            .map_err(io)?;
        sync_after_replace(home, "the signer trust floor")?;
        self.floor = Some(next.clone());
        self.raw = Some(bytes);
        Ok(())
    }
}

fn sign_signer_floor(
    cp: &OriginCheckpoint,
    key: &Ed25519KeyPair,
    trusted: &[u8; 32],
) -> Result<Vec<u8>> {
    let payload = format_checkpoint_payload(SIGNER_FLOOR_HEADER, cp);
    let sig = key.sign(payload.as_bytes());
    let kid = signature_hex(key.public_key().as_ref());
    let sig_hex = signature_hex(sig.as_ref());
    let bytes = format!("{payload}\n---\nsig {kid} {sig_hex}\n").into_bytes();
    let verified = verify_signer_floor(&bytes, trusted)?;
    if verified != *cp {
        return Err(refusal(
            "toolchain.trust-refused",
            "signer trust floor self-verification mismatch",
        ));
    }
    Ok(bytes)
}

fn verify_signer_floor(bytes: &[u8], trusted: &[u8; 32]) -> Result<OriginCheckpoint> {
    let (payload, cp, sigs) = parse_checkpoint_with_header(bytes, SIGNER_FLOOR_HEADER)?;
    let expected_kid = signature_hex(trusted);
    if sigs.len() != 1 || sigs[0].0 != expected_kid {
        return Err(refusal(
            "toolchain.ledger-invalid",
            "signer trust floor key mismatch",
        ));
    }
    UnparsedPublicKey::new(&ED25519, trusted)
        .verify(payload.as_bytes(), &sigs[0].1)
        .map_err(|_| {
            refusal(
                "toolchain.ledger-invalid",
                "signer trust floor signature invalid",
            )
        })?;
    Ok(cp)
}
