use exact_toolchain::{
    local::directory,
    release::{signature_hex, sync_after_replace},
    Refusal, Result,
};
use ring::rand::{SecureRandom, SystemRandom};
use rustix::{
    fs::{mkdirat, openat, renameat, statat, unlinkat, AtFlags, Mode, OFlags},
    io::Errno,
};
use std::{fs::File, io::Write, path::Path};

pub(super) fn exists(dir: &File, path: &Path) -> Result<bool> {
    match statat(dir, path, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(_) => Ok(true),
        Err(Errno::NOENT) => Ok(false),
        Err(e) => Err(super::io(e)),
    }
}

pub(super) fn create_commits(dir: &File) -> Result<File> {
    let name = Path::new("commits");
    match mkdirat(dir, name, Mode::from_bits_truncate(0o755)) {
        Ok(()) | Err(Errno::EXIST) => directory(dir, name),
        Err(e) => Err(super::io(e)),
    }
}

pub(super) struct Staged<'a> {
    root: &'a File,
    name: String,
}

impl<'a> Staged<'a> {
    pub(super) fn new(root: &'a File, bytes: &[u8]) -> Result<Self> {
        let mut id = [0; 16];
        SystemRandom::new()
            .fill(&mut id)
            .map_err(|_| super::io("cannot name publication stage"))?;
        let name = format!(".publish-{}", signature_hex(&id));
        let mut file = File::from(
            openat(
                root,
                name.as_str(),
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::from_bits_truncate(0o644),
            )
            .map_err(super::io)?,
        );
        let stage = Self { root, name };
        exact_toolchain::release::observe("write", "stage", bytes.len());
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(super::io)?;
        Ok(stage)
    }

    /// Replaces whatever holds the name: the caller has verified these bytes for it.
    pub(super) fn install(self, dest: &File, path: &Path) -> Result<()> {
        renameat(self.root, self.name.as_str(), dest, path).map_err(super::io)
    }

    /// Replaces the head whatever holds its name. The rename is relative to the origin's
    /// handle, so a link there is replaced, never followed; only a directory cannot be.
    pub(super) fn replace(self, path: &Path) -> Result<()> {
        match renameat(self.root, self.name.as_str(), self.root, path) {
            Err(Errno::ISDIR) => Err(Refusal {
                code: "toolchain.head-invalid",
                reason: "remove the directory at head.json under the origin, then run --repair-head ORIGIN PRIVATE_KEY_DER".into(),
            }),
            renamed => renamed.map_err(super::io),
        }?;
        sync_after_replace(self.root, "head.json")
    }
}

impl Drop for Staged<'_> {
    fn drop(&mut self) {
        let _ = unlinkat(self.root, self.name.as_str(), AtFlags::empty());
    }
}
