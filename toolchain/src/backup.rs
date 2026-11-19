use super::{refusal, Ledger, Result, Signer};
use exact_toolchain::digest;
use exact_toolchain::release::{observe, read, staged_file};
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, process::Command};

const RECEIPT_BYTES: usize = 8 + 64;

pub(super) struct Backup {
    command: PathBuf,
    receipt: PathBuf,
}

impl Backup {
    pub(super) fn configured(signer: &Signer) -> Result<Self> {
        let command = std::env::var_os("EXACT_TOOLCHAIN_BACKUP_COMMAND")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or_else(|| {
                refusal(
                    "toolchain.backup-unconfigured",
                    "set EXACT_TOOLCHAIN_BACKUP_COMMAND to the absolute path of the signer backup executable",
                )
            })?;
        Ok(Self {
            command,
            receipt: signer.path.with_extension("ledger.backup"),
        })
    }

    /// Checks any retained evidence even when an operator explicitly retries the backup.
    pub(super) fn covered(&self, ledger: &Ledger) -> Result<bool> {
        if fs::symlink_metadata(&self.receipt)
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            return Ok(ledger.bytes().is_empty());
        }
        let invalid = || {
            refusal(
                "toolchain.backup-pending",
                "restore the trusted signer backup receipt before backing up or publishing",
            )
        };
        let behind = || {
            refusal(
            "toolchain.ledger-behind",
            "restore a signer ledger that extends the last backup receipt, or retire this key and start a new stream",
        )
        };
        let receipt = read(
            &self.receipt,
            128,
            "backup-receipt",
            "toolchain.backup-pending",
        )
        .map_err(|_| invalid())?;
        if receipt.len() == 128 {
            // A legacy receipt still proves its row existed. Back up again to bind its prefix.
            if ledger
                .heads
                .iter()
                .any(|head| receipt == head.signature.as_bytes())
            {
                return Ok(false);
            }
            return Err(behind());
        }
        let receipt: [u8; RECEIPT_BYTES] = receipt.try_into().map_err(|_| invalid())?;
        let (length, hash) = receipt.split_at(8);
        let length = usize::try_from(u64::from_be_bytes(length.try_into().unwrap()))
            .map_err(|_| behind())?;
        let prefix = ledger.bytes().get(..length).ok_or_else(behind)?;
        observe("hash", "backed-ledger", prefix.len());
        if digest(prefix).as_bytes() != hash {
            return Err(behind());
        }
        Ok(prefix.len() == ledger.bytes().len())
    }

    pub(super) fn confirm(&self, ledger: &Ledger) -> Result<()> {
        if self.covered(ledger)? {
            return Ok(());
        }
        Err(refusal(
            "toolchain.backup-pending",
            "complete the last signer ledger backup with --backup PRIVATE_KEY_DER before publishing or repairing the head",
        ))
    }

    pub(super) fn run(&self, signer: &Signer) -> Result<()> {
        let failed = || {
            refusal(
                "toolchain.backup-failed",
                "the signed row is durable; fix the backup executable or destination and run --backup PRIVATE_KEY_DER, then repair the head",
            )
        };
        let ledger = signer.ledger.bytes();
        let mut receipt = [0; RECEIPT_BYTES];
        receipt[..8].copy_from_slice(&(ledger.len() as u64).to_be_bytes());
        observe("hash", "backup-ledger", ledger.len());
        receipt[8..].copy_from_slice(digest(ledger).as_bytes());
        let status = Command::new(&self.command)
            .args([&signer.path, &signer.records])
            .status()
            .map_err(|_| failed())?;
        if !status.success() {
            return Err(failed());
        }
        let directory = self.receipt.parent().expect("the ledger has a directory");
        staged_file(directory, &receipt, fs::Permissions::from_mode(0o600))
            .and_then(|stage| stage.persist(&self.receipt).map_err(super::io))
            .and_then(|_| signer.directory.sync_all().map_err(super::io))
            .map_err(|_| failed())?;
        observe("backup", "completed", 1);
        Ok(())
    }
}
