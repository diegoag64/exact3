use crate::{Error, Result};
use std::ffi::{OsStr, OsString};
#[cfg(not(unix))]
use std::fs;
use std::fs::File;
use std::io;
use std::path::Path;
#[cfg(not(unix))]
use std::path::PathBuf;

#[cfg(unix)]
use rustix::fs::{self as at, AtFlags, Dir, Mode, OFlags};

pub(crate) struct Directory {
    #[cfg(unix)]
    file: File,
    #[cfg(not(unix))]
    path: PathBuf,
}

#[cfg(unix)]
const DIRECTORY: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

impl Directory {
    pub fn open(path: &Path) -> Result<Self> {
        #[cfg(unix)]
        return Ok(Self {
            file: at::open(path, DIRECTORY, Mode::empty())
                .map_err(io::Error::from)?
                .into(),
        });
        #[cfg(not(unix))]
        {
            if !path.symlink_metadata()?.is_dir() {
                return Err(invalid("delivery directory must not be a symlink"));
            }
            Ok(Self { path: path.into() })
        }
    }

    #[cfg(not(unix))]
    fn checked_path(&self) -> io::Result<&Path> {
        for directory in self.path.ancestors() {
            if !directory.symlink_metadata()?.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "delivery directory must not be a symlink",
                ));
            }
        }
        Ok(&self.path)
    }

    pub fn child(&self, name: impl AsRef<OsStr>) -> Result<Option<Self>> {
        #[cfg(unix)]
        let result = at::openat(&self.file, name.as_ref(), DIRECTORY, Mode::empty())
            .map(|fd| Self { file: fd.into() })
            .map_err(io::Error::from)
            .map_err(Error::from);
        #[cfg(not(unix))]
        let result = Self::open(&self.checked_path()?.join(name.as_ref()));
        match result {
            Err(Error::Io(error)) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            result => result.map(Some),
        }
    }

    pub fn create(&self, name: impl AsRef<OsStr>) -> io::Result<()> {
        #[cfg(unix)]
        return at::mkdirat(&self.file, name.as_ref(), Mode::RWXU).map_err(io::Error::from);
        #[cfg(not(unix))]
        fs::create_dir(self.checked_path()?.join(name.as_ref()))
    }

    pub fn ensure(&self, name: &str) -> Result<Self> {
        match self.create(name) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
        self.child(name)?.ok_or(Error::StaleRelease)
    }

    pub fn names(&self) -> Result<Vec<OsString>> {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let mut entries = Vec::new();
            for entry in Dir::read_from(&self.file).map_err(io::Error::from)? {
                let entry = entry.map_err(io::Error::from)?;
                if entry.file_name() != c"." && entry.file_name() != c".." {
                    entries.push(OsStr::from_bytes(entry.file_name().to_bytes()).into());
                }
            }
            Ok(entries)
        }
        #[cfg(not(unix))]
        fs::read_dir(self.checked_path()?)?
            .map(|entry| Ok(entry?.file_name()))
            .collect()
    }

    pub fn open_file(&self, name: impl AsRef<OsStr>, write: bool) -> Result<Option<File>> {
        #[cfg(unix)]
        {
            let access = if write { OFlags::RDWR } else { OFlags::RDONLY };
            let flags = access | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
            match at::openat(&self.file, name.as_ref(), flags, Mode::empty()) {
                Ok(fd) => {
                    let file = File::from(fd);
                    if !file.metadata()?.is_file() {
                        return Err(invalid("delivery file must be regular"));
                    }
                    Ok(Some(file))
                }
                Err(rustix::io::Errno::NOENT) => Ok(None),
                Err(error) => Err(io::Error::from(error).into()),
            }
        }
        #[cfg(not(unix))]
        crate::record::open_existing(&self.checked_path()?.join(name.as_ref()), write)
    }

    pub fn create_file(&self, name: impl AsRef<OsStr>) -> Result<File> {
        #[cfg(unix)]
        return Ok(at::openat(
            &self.file,
            name.as_ref(),
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::RUSR | Mode::WUSR,
        )
        .map_err(io::Error::from)?
        .into());
        #[cfg(not(unix))]
        Ok(fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.checked_path()?.join(name.as_ref()))?)
    }

    pub fn rename(
        &self,
        from: impl AsRef<OsStr>,
        to: &Self,
        name: impl AsRef<OsStr>,
    ) -> io::Result<()> {
        #[cfg(unix)]
        return at::renameat(&self.file, from.as_ref(), &to.file, name.as_ref())
            .map_err(io::Error::from);
        #[cfg(not(unix))]
        fs::rename(
            self.checked_path()?.join(from.as_ref()),
            to.checked_path()?.join(name.as_ref()),
        )
    }

    pub fn unlink_file(&self, name: &OsStr) -> io::Result<()> {
        #[cfg(unix)]
        return at::unlinkat(&self.file, name, AtFlags::empty()).map_err(io::Error::from);
        #[cfg(not(unix))]
        fs::remove_file(self.checked_path()?.join(name))
    }

    pub fn sync(&self) -> Result<()> {
        #[cfg(unix)]
        return self.file.sync_all().map_err(Error::SyncDirectory);
        #[cfg(not(unix))]
        crate::record::sync_dir(self.checked_path()?)
    }

    pub fn clear(&self) -> Result<()> {
        for name in self.names()? {
            match self.child(&name) {
                Ok(Some(child)) => {
                    child.clear()?;
                    self.remove_empty(&name)?;
                }
                Ok(None) => {}
                Err(Error::Io(error)) if is_leaf(&error) => self.unlink_file(&name)?,
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    pub fn remove_empty(&self, name: &OsStr) -> io::Result<()> {
        #[cfg(unix)]
        return at::unlinkat(&self.file, name, AtFlags::REMOVEDIR).map_err(io::Error::from);
        #[cfg(not(unix))]
        fs::remove_dir(self.checked_path()?.join(name))
    }
}

pub(crate) fn invalid(message: &'static str) -> Error {
    io::Error::new(io::ErrorKind::InvalidData, message).into()
}

pub(crate) fn is_leaf(error: &io::Error) -> bool {
    if matches!(
        error.kind(),
        io::ErrorKind::NotADirectory | io::ErrorKind::InvalidData
    ) {
        return true;
    }
    #[cfg(unix)]
    if error.raw_os_error() == Some(rustix::io::Errno::LOOP.raw_os_error()) {
        return true;
    }
    false
}
