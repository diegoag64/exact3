use crate::cache_update::CacheUpdate;
use crate::fetch::{Deadline, Origin};
use crate::local::{keep, located, read_app, separate};
use crate::release::{
    commit_path, signed_message, staged_file, sync_after_replace, trusted_key, unix_time,
    verify_head, CommitRecord, ReleaseReceipt,
};
use crate::{digest, io, pin_from, refuse, Result, TARGET};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::{
    fs::{File, Metadata},
    path::Path,
    sync::Arc,
};

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Current,
    Available,
    Updated,
}

#[derive(Serialize)]
pub struct Update {
    pub status: Status,
    pub previous: String,
    pub toolchain: String,
    pub commit: String,
    pub sequence: u64,
    pub head_age_seconds: u64,
    pub head_future_seconds: u64,
    pub head_age_warning: bool,
}

const HEAD_WARNING_SECONDS: u64 = 3 * 24 * 60 * 60;
const FUTURE_ALLOWANCE_SECONDS: u64 = 5 * 60;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedReceipt {
    sequence: u64,
    head_sha256: String,
    signed_at: Option<u64>,
}

impl SavedReceipt {
    fn matches(&self, receipt: &ReleaseReceipt) -> Result<bool> {
        if self.sequence == 0 || !crate::hex(&self.head_sha256, 64) {
            return Err(invalid_receipt());
        }
        let same = self.sequence == receipt.sequence
            && self.signed_at == Some(receipt.signed_at)
            && self.head_sha256 == receipt.head_sha256;
        if receipt.sequence < self.sequence || receipt.sequence == self.sequence && !same {
            return Err(stale(self.sequence));
        }
        Ok(same)
    }
}

#[derive(Deserialize)]
struct SavedRelease {
    #[serde(
        default,
        rename = "toolchainRelease",
        deserialize_with = "present_receipt"
    )]
    applied: Option<SavedReceipt>,
    #[serde(
        default,
        rename = "toolchainVerifiedRelease",
        deserialize_with = "present_receipt"
    )]
    verified: Option<SavedReceipt>,
    #[serde(default, rename = "toolchainTrustMigrated")]
    trust_migrated: bool,
}

fn present_receipt<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<SavedReceipt>, D::Error> {
    SavedReceipt::deserialize(deserializer).map(Some)
}

impl Update {
    pub fn text(&self) -> String {
        let status = match self.status {
            Status::Current => format!("Toolchain {} is current", self.toolchain),
            Status::Available => format!(
                "Toolchain {} is available; retaining {}",
                self.toolchain, self.previous
            ),
            Status::Updated => format!("Updated toolchain to {}", self.toolchain),
        };
        // A signed time ahead of this clock has no age: it is said to be ahead, and past the
        // allowance the clocks are named as what to check.
        let ahead = self.head_future_seconds;
        if ahead > 0 {
            let far = ahead > FUTURE_ALLOWANCE_SECONDS;
            let check = far.then_some("; check this clock and the signer's");
            let check = check.unwrap_or_default();
            return format!(
                "{status}\nThe head's signed time is {ahead} s ahead of this clock{check}."
            );
        }
        let age = self.head_age_seconds;
        if self.head_age_warning {
            format!("{status}\nWARNING: the origin head's signed time is {age} s old (older than three days). The origin may be withholding newer releases. Contact the release operator to confirm the current head.")
        } else {
            format!("{status}\nThe head's signed time is {age} s old.")
        }
    }
}

fn invalid_receipt() -> crate::Refusal {
    refuse("toolchain.receipt-invalid", "repair the saved head receipt")
}

fn stale(sequence: u64) -> crate::Refusal {
    refuse(
        "toolchain.head-stale",
        format!("expected a head above sequence {sequence} or the same verified head"),
    )
}

/// Development only: announces a point and waits there until the FIFO named by
/// `EXACT_TOOLCHAIN_HOLD` has a reader, so a test acts at that point and nowhere else. The
/// name is opened for writing as it is: nothing is created or truncated, and anything there
/// that is not a pipe is left unwritten.
pub fn hold(point: &str) {
    let named = cfg!(debug_assertions).then(|| std::env::var_os("EXACT_TOOLCHAIN_HOLD"));
    if let Some(fifo) = named.flatten() {
        eprintln!("toolchain-hold {point}");
        use std::{io::Write, os::unix::fs::FileTypeExt};
        let pipe = std::fs::OpenOptions::new().write(true).open(fifo).ok();
        let pipe = pipe.filter(|file| file.metadata().is_ok_and(|m| m.file_type().is_fifo()));
        let _ = pipe.map(|mut pipe| pipe.write_all(point.as_bytes()));
    }
}

pub fn update(app: &Path, origin: &Path, check: bool) -> Result<Update> {
    let cache = std::env::var_os("EXACT_TOOLCHAIN_CACHE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| app.join(".exact/toolchain"));
    update_in_cache(app, origin, &cache, check)
}

pub fn update_in_cache(app: &Path, origin: &Path, cache: &Path, check: bool) -> Result<Update> {
    let deadline = Deadline::new()?;
    let url = origin.to_str().is_some_and(located);
    let (places, cache_index, spelt) = if url {
        (separate(&[cache, app], Some((1, 0)))?, 0, origin.to_owned())
    } else {
        let spelt = std::path::absolute(origin).map_err(io)?;
        let (origin, cache, app) = (origin.to_owned(), cache.to_owned(), app.to_owned());
        (
            deadline.run("origin directory", move || {
                separate(&[&origin, &cache, &app], Some((2, 1)))
            })?,
            1,
            spelt,
        )
    };
    let places = Arc::new(places);
    let confirm_places = || {
        if url {
            places.confirm()
        } else {
            let places = places.clone();
            deadline.run("origin directory", move || places.confirm())
        }
    };
    let keep = || {
        keep(
            &spelt,
            places.path(cache_index),
            places.path(cache_index + 1),
        )
    };
    let (cache, app) = (
        places.path(cache_index).to_owned(),
        places.path(cache_index + 1),
    );
    let source = if cache_index == 0 {
        origin
    } else {
        places.path(0)
    };
    let source = Origin::open(source, "toolchain.offline", deadline)?;
    let bytes = source.head()?;
    let head = verify_head(&bytes, &trusted_key()?)?;
    if head.target != TARGET {
        return Err(refuse(
            "toolchain.head-target",
            format!("use an origin for {TARGET}"),
        ));
    }
    let lock = File::open(app).map_err(io)?;
    if cfg!(debug_assertions) && std::env::var_os("EXACT_TOOLCHAIN_WORK_COUNTS").is_some() {
        eprintln!("toolchain-app-lock");
    }
    lock.lock().map_err(io)?;
    let now = unix_time()?;
    let path = app.join("app.json");
    let (original, _) = read_app(&path)?;
    let mut config: Value = serde_json::from_slice(&original)
        .map_err(|_| refuse("toolchain.app-invalid", "repair app.json: it is not JSON"))?;
    let previous = pin_from(&config)?;
    let saved: SavedRelease = serde_json::from_slice(&original).map_err(|_| invalid_receipt())?;
    let prepared_trust = crate::trust_bridge::verify_origin_prepare(
        &lock,
        app,
        &source,
        &head,
        now,
        saved.trust_migrated,
    )?;
    let receipt = ReleaseReceipt {
        sequence: head.sequence,
        head_sha256: digest(signed_message(&head).as_bytes()),
        signed_at: head.signed_at,
    };
    let same = |saved: Option<SavedReceipt>| saved.map_or(Ok(false), |row| row.matches(&receipt));
    let verified = same(saved.verified)?;
    let current = same(saved.applied)?;
    if current && previous != head.core_sha256 {
        return Err(stale(head.sequence));
    }
    let head_age_seconds = now.saturating_sub(head.signed_at);
    let mut result = Update {
        status: if current {
            Status::Current
        } else {
            Status::Available
        },
        previous: format!("sha256:{previous}"),
        toolchain: format!("sha256:{}", head.core_sha256),
        commit: head.commit,
        sequence: head.sequence,
        head_age_seconds,
        head_future_seconds: head.signed_at.saturating_sub(now),
        head_age_warning: head_age_seconds > HEAD_WARNING_SECONDS,
    };
    let stamp_migrated = prepared_trust.is_some() && !saved.trust_migrated;
    if check {
        if let Some(prepared) = &prepared_trust {
            crate::trust_bridge::save_state(app, &prepared.outcome.next_state)?;
        }
        if (!current && !verified) || stamp_migrated {
            if !current && !verified {
                config["toolchainVerifiedRelease"] = serde_json::to_value(&receipt).map_err(io)?;
            }
            if prepared_trust.is_some() {
                config["toolchainTrustMigrated"] = Value::Bool(true);
            }
            let metadata = confirm_app(&path, &original)?;
            let stage = stage_app(app, &config, metadata)?;
            confirm_app(&path, &original)?;
            confirm_places()?;
            stage.persist(&path).map_err(io)?;
            sync_after_replace(&lock, "app.json")?;
        }
        return Ok(result);
    }
    if current {
        if let Some(prepared) = &prepared_trust {
            crate::trust_bridge::save_state(app, &prepared.outcome.next_state)?;
            if stamp_migrated {
                config["toolchainTrustMigrated"] = Value::Bool(true);
                let metadata = confirm_app(&path, &original)?;
                let stage = stage_app(app, &config, metadata)?;
                confirm_app(&path, &original)?;
                confirm_places()?;
                stage.persist(&path).map_err(io)?;
                sync_after_replace(&lock, "app.json")?;
            }
        }
        keep();
        return Ok(result);
    }
    drop(lock);
    let record = source.record(&commit_path(&result.commit)?)?;
    if digest(&record) != head.record_sha256 {
        return Err(refuse(
            "toolchain.hash-mismatch",
            "commit record differs from the signed head",
        ));
    }
    let record = CommitRecord::parse(&record, &result.commit, Some(&head.target))?;
    if record.core_hash() != head.core_sha256 {
        return Err(refuse(
            "toolchain.hash-mismatch",
            "core pin differs from the signed head",
        ));
    }
    let mut cache = CacheUpdate::new(cache)?;
    record.verify_archives(
        |hash, size| source.archive(hash, Some(size)),
        |archive| cache.stage(archive),
    )?;
    let lock = File::open(app).map_err(io)?;
    lock.lock().map_err(io)?;
    let metadata = confirm_app(&path, &original)?;
    if let Some(prepared) = &prepared_trust {
        crate::trust_bridge::confirm_and_persist_activation(&lock, app, prepared, unix_time()?)?;
        config["toolchainTrustMigrated"] = Value::Bool(true);
    } else if crate::trust_bridge::load_state(&lock)?.is_some() {
        return Err(refuse(
            "toolchain.trust-downgrade",
            "trust state was installed while this legacy update ran; retry under trust verification",
        ));
    }
    config["toolchain"] = Value::from(result.toolchain.clone());
    config["toolchainRelease"] = serde_json::to_value(receipt).map_err(io)?;
    config
        .as_object_mut()
        .expect("a pin is an object")
        .remove("toolchainVerifiedRelease");
    let stage = stage_app(app, &config, metadata)?;
    cache.publish()?;
    hold("pin");
    confirm_app(&path, &original)?;
    confirm_places()?;
    cache.confirm()?;
    stage.persist(&path).map_err(io)?;
    cache.commit();
    keep();
    sync_after_replace(&lock, "app.json")?;
    result.status = Status::Updated;
    Ok(result)
}

fn stage_app(app: &Path, config: &Value, metadata: Metadata) -> Result<tempfile::NamedTempFile> {
    let mut next = serde_json::to_vec_pretty(config).map_err(io)?;
    next.push(b'\n');
    staged_file(app, &next, metadata.permissions())
}

fn confirm_app(path: &Path, original: &[u8]) -> Result<Metadata> {
    let (current, metadata) =
        read_app(path).map_err(|e| refuse("toolchain.app-changed", e.reason))?;
    if current != original {
        return Err(refuse(
            "toolchain.app-changed",
            "retry from an unchanged regular app.json",
        ));
    }
    Ok(metadata)
}
