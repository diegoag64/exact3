use super::{refusal, ReleaseHead, Result, Signer};
use exact_toolchain::release::{observe, read, staged_file};
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, process::Command};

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

    pub(super) fn confirm(&self, last: Option<&ReleaseHead>) -> Result<()> {
        let pending = || {
            refusal(
                "toolchain.backup-pending",
                "complete the last signer ledger backup with --backup PRIVATE_KEY_DER before signing again",
            )
        };
        if last.is_none()
            && fs::symlink_metadata(&self.receipt)
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            return Ok(());
        }
        let receipt = read(
            &self.receipt,
            128,
            "backup-receipt",
            "toolchain.backup-pending",
        )
        .map_err(|_| pending())?;
        if last.is_some_and(|head| receipt == head.signature.as_bytes()) {
            Ok(())
        } else {
            Err(pending())
        }
    }

    pub(super) fn run(&self, signer: &Signer, head: &ReleaseHead) -> Result<()> {
        let failed = || {
            refusal(
                "toolchain.backup-failed",
                "the signed row is durable; fix the backup executable or destination and run --backup PRIVATE_KEY_DER, then repair the head",
            )
        };
        let status = Command::new(&self.command)
            .args([&signer.path, &signer.records])
            .status()
            .map_err(|_| failed())?;
        if !status.success() {
            return Err(failed());
        }
        let directory = self.receipt.parent().expect("the ledger has a directory");
        staged_file(
            directory,
            head.signature.as_bytes(),
            fs::Permissions::from_mode(0o600),
        )
        .and_then(|stage| stage.persist(&self.receipt).map_err(super::io))
        .and_then(|_| signer.directory.sync_all().map_err(super::io))
        .map_err(|_| failed())?;
        observe("backup", "completed", 1);
        Ok(())
    }
}
