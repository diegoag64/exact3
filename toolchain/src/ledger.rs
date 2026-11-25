use super::{io, refusal, Durable};
use exact_toolchain::release::{
    observe, staged_file, sync_after_replace, verify_head, ReleaseHead,
};
use exact_toolchain::Result;
use std::{
    fs::{self, File, Permissions},
    os::unix::fs::PermissionsExt,
    path::Path,
};

pub(super) struct Ledger {
    bytes: Vec<u8>,
    /// Row `n` holds sequence `n + 1`: `load` admits no other order.
    pub(super) heads: Vec<ReleaseHead>,
}

impl Ledger {
    pub(super) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(super) fn load(path: &Path, key: &[u8; 32]) -> Result<Self> {
        let invalid = || {
            refusal(
                "toolchain.ledger-invalid",
                "restore the complete signer ledger from its trusted backup",
            )
        };
        let unavailable = || {
            refusal(
                "toolchain.ledger-unavailable",
                "restore a signer ledger from its trusted backup; initialize an empty ledger only for a new key and origin",
            )
        };
        let bytes = match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_file() => fs::read(path).map_err(|_| unavailable())?,
            Ok(_) => return Err(invalid()),
            Err(_) => return Err(unavailable()),
        };
        let mut heads: Vec<ReleaseHead> = Vec::new();
        for line in bytes.split_inclusive(|byte| *byte == b'\n') {
            let line = line.strip_suffix(b"\n").ok_or_else(invalid)?;
            if line.len() as u64 > exact_toolchain::release::HEAD_LIMIT {
                return Err(invalid());
            }
            let head = verify_head(line, key).map_err(|_| invalid())?;
            if head.sequence != heads.len() as u64 + 1
                || heads.last().is_some_and(|row| row.target != head.target)
            {
                return Err(invalid());
            }
            heads.push(head);
        }
        Ok(Self { bytes, heads })
    }

    pub(super) fn last(&self) -> Option<&ReleaseHead> {
        self.heads.last()
    }

    pub(super) fn next_sequence(&self) -> Result<u64> {
        next_sequence(self.last().map_or(0, |head| head.sequence))
    }

    pub(super) fn recorded(&self, commit: &str) -> Option<&ReleaseHead> {
        self.heads.iter().rev().find(|head| head.commit == commit)
    }

    pub(super) fn append(&mut self, path: &Path, home: &File, head: &[u8]) -> Result<Durable> {
        self.bytes.extend_from_slice(head);
        self.bytes.push(b'\n');
        observe("write", "ledger", self.bytes.len());
        let parent = path
            .parent()
            .ok_or_else(|| io("signer ledger needs a directory"))?;
        staged_file(parent, &self.bytes, Permissions::from_mode(0o600))?
            .persist(path)
            .map_err(io)?;
        sync_after_replace(home, "the signer ledger").map(|()| Durable)
    }
}

fn next_sequence(sequence: u64) -> Result<u64> {
    sequence.checked_add(1).ok_or_else(|| {
        refusal(
            "toolchain.sequence-exhausted",
            "the signing sequence is exhausted; use a new stream",
        )
    })
}

#[cfg(test)]
#[path = "ledger_tests.rs"]
mod tests;
