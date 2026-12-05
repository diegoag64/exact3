use crate::{
    digest, hex, io,
    local::{read_app_at, read_confined_optional, regular},
    refuse, release, Result,
};
use ring::rand::{SecureRandom, SystemRandom};
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
use rustix::fs::{renameat_with, RenameFlags};
use rustix::{
    fs::{openat, statat, unlinkat, AtFlags, Mode, OFlags},
    io::Errno,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, Metadata, Permissions},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
};

pub(crate) const APP_NAME: &str = "app.json";
const PENDING: &str = ".toolchain-app-exchange.json";
const PREFIX: &str = ".trust-stage-";
/// The exchange is durable and app.json is the stamp; only removing what it displaced failed.
pub(crate) const CLEANUP: &str = "toolchain.app-cleanup-pending";
/// Both files are kept: app.json, which may hold the new pin, and the saved file it displaced.
pub(crate) const SAVED: &str = "toolchain.app-saved";

pub(crate) fn changed() -> crate::Refusal {
    refuse(
        "toolchain.app-changed",
        "retry from an unchanged regular app.json",
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Identity(u64, u64);

impl Identity {
    pub(crate) fn of(meta: &Metadata) -> Self {
        Self(meta.dev(), meta.ino())
    }

    /// Widened as `MetadataExt::dev` and `ino` widen them: `dev_t` is `i32` on Apple targets.
    #[allow(clippy::unnecessary_cast)]
    pub(crate) fn named(dir: &File, name: &str) -> rustix::io::Result<Self> {
        statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).map(|s| Self(s.st_dev as u64, s.st_ino as u64))
    }
}

/// The trust directory by identity, and the checkpoint enrollment verified by identity, mode
/// and the SHA-256 of its bytes.
#[derive(Serialize, Deserialize)]
pub(crate) struct Checkpoint {
    pub(crate) exact: Identity,
    pub(crate) state: Recorded,
}

impl Checkpoint {
    pub(crate) fn confirm(&self, app: &File) -> Result<()> {
        let exact = crate::local::directory(app, Path::new(".exact"));
        if exact.is_ok_and(|dir| {
            dir.metadata().is_ok_and(|m| Identity::of(&m) == self.exact)
                && self.state.matches(&dir, crate::trust_bridge::STATE_NAME)
                && Identity::named(app, ".exact") == Ok(self.exact)
        }) {
            return Ok(());
        }
        Err(refuse(
            "toolchain.trust-state-invalid",
            "restore the verified .exact directory and trust checkpoint before retrying",
        ))
    }
}

pub(crate) struct Stage<'a> {
    dir: &'a File,
    pub(crate) name: String,
    file: File,
    sha256: String,
    cleanup: bool,
}

impl<'a> Stage<'a> {
    pub(crate) fn new(dir: &'a File, bytes: &[u8], mode: Permissions) -> Result<Self> {
        let mut random = [0; 16];
        SystemRandom::new()
            .fill(&mut random)
            .map_err(|_| io("cannot name a toolchain stage"))?;
        let suffix: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let name = format!("{PREFIX}{suffix}");
        let file = File::from(
            openat(
                dir,
                name.as_str(),
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::from_bits_truncate(0o600),
            )
            .map_err(io)?,
        );
        let mut stage = Self {
            dir,
            name,
            file,
            sha256: digest(bytes),
            cleanup: true,
        };
        stage.file.write_all(bytes).map_err(io)?;
        stage.file.set_permissions(mode).map_err(io)?;
        stage.file.sync_all().map_err(io)?;
        Ok(stage)
    }

    pub(crate) fn recorded(&self) -> Result<Recorded> {
        let meta = self.file.metadata().map_err(io)?;
        Ok(Recorded {
            identity: Identity::of(&meta),
            mode: meta.mode(),
            bytes: meta.len(),
            sha256: self.sha256.clone(),
        })
    }

    pub(crate) fn install_new(&self, name: &str) -> Result<()> {
        #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
        return renameat_with(
            self.dir,
            self.name.as_str(),
            self.dir,
            name,
            RenameFlags::NOREPLACE,
        )
        .map_err(io);
        #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
        Err(io(
            "toolchain publication requires an atomic rename without replacement",
        ))
    }
}

impl Drop for Stage<'_> {
    fn drop(&mut self) {
        if self.cleanup {
            let _ = unlinkat(self.dir, self.name.as_str(), AtFlags::empty());
        }
    }
}

/// A file as the exchange left it: its identity, mode and bytes. Identity alone is not
/// enough, since an editor can rewrite a file in place.
#[derive(Serialize, Deserialize)]
pub(crate) struct Recorded {
    identity: Identity,
    mode: u32,
    bytes: u64,
    sha256: String,
}

impl Recorded {
    pub(crate) fn of(bytes: &[u8], meta: &Metadata) -> Self {
        Self {
            identity: Identity::of(meta),
            mode: meta.mode(),
            bytes: bytes.len() as u64,
            sha256: digest(bytes),
        }
    }

    fn matches(&self, app: &File, name: &str) -> bool {
        let Ok((file, meta)) = regular(app, Path::new(name), "", "") else {
            return false;
        };
        if Identity::of(&meta) != self.identity
            || meta.mode() != self.mode
            || meta.len() != self.bytes
        {
            return false;
        }
        let mut bytes = Vec::new();
        file.take(self.bytes.saturating_add(1))
            .read_to_end(&mut bytes)
            .is_ok()
            && bytes.len() as u64 == self.bytes
            && digest(&bytes) == self.sha256
            && Identity::named(app, name) == Ok(self.identity)
    }
}

/// Refuses unless app.json is still the file, mode and bytes read under the lock.
pub(crate) fn confirm_unchanged(app: &File, bytes: &[u8], meta: &Metadata) -> Result<()> {
    if Recorded::of(bytes, meta).matches(app, APP_NAME) {
        Ok(())
    } else {
        Err(changed())
    }
}

/// Runs the commit when dropped unless disarmed: a stop that leaves the stamp visible, or
/// whose outcome is uncertain, keeps what the stamp selects.
struct Commit<F: FnOnce()>(Option<F>);

impl<F: FnOnce()> Commit<F> {
    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl<F: FnOnce()> Drop for Commit<F> {
    fn drop(&mut self) {
        if let Some(commit) = self.0.take() {
            commit();
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Pending {
    stage: String,
    stamp: Recorded,
    original: Recorded,
    checkpoint: Option<Checkpoint>,
}

impl Pending {
    fn exchange(&self, app: &File) -> Result<()> {
        #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
        return renameat_with(
            app,
            self.stage.as_str(),
            app,
            APP_NAME,
            RenameFlags::EXCHANGE,
        )
        .map_err(io);
        #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
        Err(io("toolchain publication requires atomic file exchange"))
    }

    fn saved_file(&self) -> crate::Refusal {
        refuse(
            SAVED,
            format!(
                "inspect app.json and the saved file {} before clearing {PENDING}",
                self.stage
            ),
        )
    }

    /// The exchange is durable and both files were checked; naming the pin app.json holds.
    fn cleanup_pending(&self, app: &File, error: crate::Refusal) -> crate::Refusal {
        let config = read_app_at(app, Path::new(APP_NAME))
            .ok()
            .and_then(|(bytes, _)| serde_json::from_slice(&bytes).ok());
        let pin = config.and_then(|config| crate::pin_from(&config).ok());
        let pin = pin.map_or_else(String::new, |pin| format!(", pinning sha256:{pin},"));
        let mut refusal = refuse(
            CLEANUP,
            format!(
                "app.json{pin} is in place and durable, but removing {} and {PENDING} did not complete: {}",
                self.stage, error.reason
            ),
        );
        refusal.remedy = Some("run the command again, which removes both".into());
        refusal
    }

    fn confirm_checkpoint(&self, app: &File) -> Result<()> {
        if let Some(checkpoint) = &self.checkpoint {
            checkpoint.confirm(app)?;
        }
        Ok(())
    }

    fn finish<F: FnOnce()>(&self, app: &File, commit: &mut Commit<F>) -> Result<()> {
        let displaced = Identity::named(app, &self.stage);
        if displaced == Ok(self.stamp.identity) {
            // The exchange was never made, or the original was already restored.
            commit.disarm();
            if !self.stamp.matches(app, &self.stage) {
                return Err(self.saved_file());
            }
            remove(app, &self.stage)?;
            remove(app, PENDING)?;
            return app.sync_all().map_err(io);
        }
        if displaced == Err(Errno::NOENT) {
            // Only a finished exchange or restore removes the stage; app.json is whatever
            // was saved since.
            remove(app, PENDING)?;
            return app.sync_all().map_err(io);
        }
        if !self.stamp.matches(app, APP_NAME) {
            // Replaced or rewritten since the exchange: both files are kept.
            return Err(self.saved_file());
        }
        let accepted = if self.original.matches(app, &self.stage) {
            self.confirm_checkpoint(app)
        } else {
            Err(changed())
        };
        if let Err(error) = accepted {
            self.restore(app, displaced, commit)?;
            return Err(error);
        }

        // Make the exchange durable before discarding the displaced file.
        let synced = release::sync_after_replace(app, APP_NAME);
        if let Err(error) = self.confirm_checkpoint(app) {
            self.restore(app, displaced, commit)?;
            return Err(error);
        }
        // A write that completed during the sync, to either file, keeps both.
        if !self.stamp.matches(app, APP_NAME) || !self.original.matches(app, &self.stage) {
            return Err(self.saved_file());
        }
        synced?;
        let cleanup = |error| self.cleanup_pending(app, error);
        remove(app, &self.stage).map_err(cleanup)?;
        remove(app, PENDING).map_err(cleanup)?;
        app.sync_all().map_err(io).map_err(cleanup)
    }

    fn restore<F: FnOnce()>(
        &self,
        app: &File,
        displaced: rustix::io::Result<Identity>,
        commit: &mut Commit<F>,
    ) -> Result<()> {
        // Only the stamp exactly as written is taken back.
        if displaced.is_err() || !self.stamp.matches(app, APP_NAME) {
            return Err(self.saved_file());
        }
        self.exchange(app).map_err(|error| self.unrestored(error))?;
        if Identity::named(app, &self.stage) != Ok(self.stamp.identity)
            || Identity::named(app, APP_NAME) != displaced
        {
            return Err(self.saved_file());
        }
        app.sync_all().map_err(|error| self.unrestored(io(error)))?;
        // Only a durable restore leaves nothing that selects the new entries.
        commit.disarm();
        if !self.stamp.matches(app, &self.stage) {
            return Err(self.saved_file());
        }
        remove(app, &self.stage)?;
        remove(app, PENDING)?;
        app.sync_all().map_err(io)
    }

    /// Putting the displaced file back failed, or was not made durable: both files are kept,
    /// and app.json may hold the stamp.
    fn unrestored(&self, error: crate::Refusal) -> crate::Refusal {
        let reason = format!("restoring app.json did not complete: {}", error.reason);
        refuse(SAVED, format!("{reason}; {}", self.saved_file().reason))
    }
}

fn remove(app: &File, name: &str) -> Result<()> {
    match unlinkat(app, name, AtFlags::empty()) {
        Ok(()) | Err(Errno::NOENT) => Ok(()),
        Err(error) => Err(io(error)),
    }
}

pub(crate) fn reconcile(app: &File) -> Result<()> {
    let Some(bytes) =
        read_confined_optional(app, Path::new(PENDING), 4096, "toolchain.app-changed")?
    else {
        return Ok(());
    };
    let unread = || {
        refuse(
            "toolchain.app-changed",
            format!("{PENDING} is not an exchange record; restore app.json, then remove it"),
        )
    };
    let pending: Pending = serde_json::from_slice(&bytes).map_err(|_| unread())?;
    if !pending
        .stage
        .strip_prefix(PREFIX)
        .is_some_and(|s| hex(s, 32))
    {
        return Err(unread());
    }
    pending.finish(app, &mut Commit(Some(|| {})))
}

pub(crate) fn replace(
    mut stage: Stage<'_>,
    original: &[u8],
    meta: &Metadata,
    checkpoint: Option<Checkpoint>,
    committed: impl FnOnce(),
) -> Result<()> {
    let app = stage.dir;
    let pending = Pending {
        stage: stage.name.clone(),
        stamp: stage.recorded()?,
        original: Recorded::of(original, meta),
        checkpoint,
    };
    let journal = Stage::new(
        app,
        &serde_json::to_vec(&pending).map_err(io)?,
        Permissions::from_mode(0o600),
    )?;
    journal.install_new(PENDING)?;
    stage.cleanup = false;
    app.sync_all().map_err(io)?;
    let checked = (|| {
        if !pending.original.matches(app, APP_NAME) {
            return Err(changed());
        }
        pending.confirm_checkpoint(app)?;
        pending.exchange(app).map_err(|error| {
            if pending.original.matches(app, APP_NAME) {
                error
            } else {
                changed()
            }
        })
    })();
    // An exchange refused before it was made leaves nothing to commit; finish decides.
    pending
        .finish(app, &mut Commit(Some(committed)))
        .and(checked)
}
