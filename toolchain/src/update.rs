use crate::release::{
    commit_path, read, read_record, staged_file, trusted_key, verify_head, CommitRecord,
    ReleaseReceipt, HEAD_FILE, HEAD_LIMIT,
};
use crate::{digest, io, pin_from, refuse, Result};
use serde::Serialize;
use serde_json::Value;
use std::{
    fs::{self, File},
    path::Path,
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
}

impl Update {
    pub fn text(&self) -> String {
        match self.status {
            Status::Current => format!("Toolchain {} is current", self.toolchain),
            Status::Available => format!(
                "Toolchain {} is available; retaining {}",
                self.toolchain, self.previous
            ),
            Status::Updated => format!("Updated toolchain to {}", self.toolchain),
        }
    }
}

pub fn update(app: &Path, origin: &Path, check: bool) -> Result<Update> {
    let _lock = if check {
        None
    } else {
        let lock = File::open(app).map_err(io)?;
        if cfg!(debug_assertions) && std::env::var_os("EXACT_TOOLCHAIN_WORK_COUNTS").is_some() {
            eprintln!("toolchain-app-lock");
        }
        lock.lock().map_err(io)?;
        Some(lock)
    };
    let path = app.join("app.json");
    let original = fs::read(&path).map_err(io)?;
    let mut config: Value = serde_json::from_slice(&original).map_err(io)?;
    let previous = pin_from(&config)?;
    let bytes = read(
        &origin.join(HEAD_FILE),
        HEAD_LIMIT,
        "head",
        "toolchain.offline",
    )?;
    let head = verify_head(&bytes, &trusted_key()?)?;
    let receipt = ReleaseReceipt {
        sequence: head.sequence,
        head_sha256: digest(&bytes),
    };
    let current = if let Some(known) = config.get("toolchainRelease") {
        let known: ReleaseReceipt = serde_json::from_value(known.clone())
            .map_err(|e| refuse("toolchain.receipt-invalid", e))?;
        if known.sequence == 0 || !crate::hex(&known.head_sha256, 64) {
            return Err(refuse(
                "toolchain.receipt-invalid",
                "repair the saved head receipt",
            ));
        }
        if head.sequence < known.sequence
            || (head.sequence == known.sequence
                && (known != receipt || previous != head.core_sha256))
        {
            return Err(refuse(
                "toolchain.head-stale",
                format!("expected a head above sequence {}", known.sequence),
            ));
        }
        known == receipt
    } else {
        false
    };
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
    };
    if check || current {
        return Ok(result);
    }
    let record = read_record(origin, &commit_path(&result.commit)?)?;
    if digest(&record) != head.record_sha256 {
        return Err(refuse(
            "toolchain.hash-mismatch",
            "commit record differs from the signed head",
        ));
    }
    let record = CommitRecord::parse(&record, &result.commit)?;
    if record.core_hash() != head.core_sha256 {
        return Err(refuse(
            "toolchain.hash-mismatch",
            "core pin differs from the signed head",
        ));
    }
    record.verify_archives(origin, |_, _| Ok(()))?;
    let metadata = fs::symlink_metadata(&path).map_err(io)?;
    if !metadata.is_file() || fs::read(&path).map_err(io)? != original {
        return Err(refuse(
            "toolchain.app-changed",
            "retry from an unchanged regular app.json",
        ));
    }
    config["toolchain"] = Value::from(result.toolchain.clone());
    config["toolchainRelease"] = serde_json::to_value(receipt).map_err(io)?;
    let mut next = serde_json::to_vec_pretty(&config).map_err(io)?;
    next.push(b'\n');
    let stage = staged_file(app, &next, metadata.permissions())?;
    stage.persist(&path).map_err(io)?;
    result.status = Status::Updated;
    Ok(result)
}
