use super::*;
#[cfg(test)]
use exact_store_faults::NativeOp;
use exact_store_files::{retire_name, NativeNames};
#[cfg(test)]
use std::os::unix::fs::MetadataExt;
use std::os::unix::fs::OpenOptionsExt;

pub(super) fn sync(file: &File) -> io::Result<()> {
    #[cfg(target_vendor = "apple")]
    {
        rustix::fs::fcntl_fullfsync(file).map_err(Into::into)
    }
    #[cfg(not(target_vendor = "apple"))]
    {
        file.sync_data()
    }
}

/// A test fails the first operation this answers with an error kind, in every `Names` it shares.
#[cfg(test)]
pub(super) type Fault =
    std::rc::Rc<std::cell::RefCell<Option<Box<dyn FnMut(&NativeOp) -> Option<io::ErrorKind>>>>>;

#[derive(Default)]
pub(super) struct Names {
    /// The first failed file operation, after which the outcome is unknown until reopen.
    fenced: Option<(io::ErrorKind, String)>,
    /// The file operations of every `Names` a directory builds, in order.
    #[cfg(test)]
    pub events: std::rc::Rc<std::cell::RefCell<Vec<NativeOp>>>,
    #[cfg(test)]
    pub fail: Fault,
    /// Syncs through a descriptor opened only to sync, shared like `fail`.
    #[cfg(test)]
    pub by_name: std::rc::Rc<std::cell::Cell<usize>>,
    #[cfg(any(test, feature = "observe"))]
    pub io: Io,
}
impl NativeNames for Names {
    type Name = PathBuf;
    type Error = io::Error;
    /// A descriptor opened only to sync can miss the writer's writeback error.
    fn sync_file(&mut self, _: &PathBuf) -> io::Result<()> {
        #[cfg(test)]
        self.by_name.set(self.by_name.get() + 1);
        Err(io::Error::other(
            "a staged file is synced through the descriptor that wrote it",
        ))
    }
    fn rename(&mut self, from: &PathBuf, to: &PathBuf) -> io::Result<()> {
        self.latch(|_n| {
            #[cfg(any(test, feature = "observe"))]
            {
                _n.io.renames += 1;
            }
            #[cfg(test)]
            _n.note(NativeOp::Rename(
                fs::metadata(from)?.ino(),
                from.clone(),
                to.clone(),
            ))?;
            fs::rename(from, to)
        })
    }
    fn sync_parent(&mut self, name: &PathBuf) -> io::Result<()> {
        self.directory(name.parent().ok_or(io::ErrorKind::InvalidInput)?)
    }
    fn unlink(&mut self, name: &PathBuf) -> io::Result<()> {
        self.latch(|_n| {
            #[cfg(test)]
            _n.note(NativeOp::Unlink(name.clone()))?;
            fs::remove_file(name)
        })
    }
}
impl Names {
    /// Every later mutating call refuses once one has failed.
    fn latch<T>(&mut self, op: impl FnOnce(&mut Self) -> io::Result<T>) -> io::Result<T> {
        self.check()?;
        let result = op(self);
        if let Err(e) = &result {
            self.fenced = Some((e.kind(), e.to_string()));
        }
        result
    }
    pub fn check(&self) -> io::Result<()> {
        match &self.fenced {
            Some((kind, first)) => Err(io::Error::new(*kind, format!(
                "the native writer stopped after a failed file operation ({first}); reopen the store"
            ))),
            None => Ok(()),
        }
    }
    pub fn fresh(&mut self, path: &Path) -> io::Result<File> {
        self.latch(|_n| {
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)?;
            #[cfg(test)]
            _n.note(NativeOp::Create(file.metadata()?.ino(), path.to_owned()))?;
            Ok(file)
        })
    }
    pub fn resize(&mut self, file: &File, len: u64) -> io::Result<()> {
        self.latch(|_n| {
            #[cfg(test)]
            _n.note(NativeOp::Truncate(file.metadata()?.ino(), len as usize))?;
            file.set_len(len)
        })
    }
    pub fn mkdir(&mut self, dir: &Path) -> io::Result<()> {
        self.latch(|_n| {
            #[cfg(test)]
            _n.note(NativeOp::Mkdir(dir.to_owned()))?;
            fs::create_dir(dir)
        })
    }
    pub fn rmdir(&mut self, dir: &Path) -> io::Result<()> {
        self.latch(|_n| {
            #[cfg(test)]
            _n.note(NativeOp::Rmdir(dir.to_owned()))?;
            fs::remove_dir(dir)
        })
    }
    pub fn directory(&mut self, dir: &Path) -> io::Result<()> {
        self.latch(|_n| {
            #[cfg(any(test, feature = "observe"))]
            {
                _n.io.directory_syncs += 1;
            }
            #[cfg(test)]
            _n.note(NativeOp::Directory(dir.to_owned()))?;
            File::open(dir)?.sync_all()
        })
    }
    pub fn barrier(&mut self, file: &File) -> io::Result<()> {
        self.latch(|_n| {
            #[cfg(any(test, feature = "observe"))]
            {
                _n.io.sync_calls += 1;
            }
            #[cfg(test)]
            _n.note(NativeOp::Sync(file.metadata()?.ino()))?;
            sync(file)
        })
    }
    pub fn put(&mut self, file: &File, at: u64, b: &[u8]) -> io::Result<()> {
        self.latch(|_n| {
            #[cfg(any(test, feature = "observe"))]
            {
                _n.io.write_calls += 1;
                _n.io.write_bytes += b.len() as u64;
            }
            #[cfg(test)]
            _n.note(NativeOp::Write(
                file.metadata()?.ino(),
                at as usize,
                b.to_vec(),
            ))?;
            file.write_all_at(b, at)
        })
    }
    /// Syncs the descriptor that wrote the staged file, renames it and syncs its directory.
    pub fn publish(&mut self, file: &File, from: &Path, to: &Path) -> io::Result<()> {
        self.barrier(file)?;
        self.name_synced(from, to)
    }
    pub fn name_synced(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        self.rename(&from.to_owned(), &to.to_owned())?;
        self.directory(to.parent().ok_or(io::ErrorKind::InvalidInput)?)
    }
    pub fn bytes(&mut self, to: &Path, b: &[u8]) -> io::Result<()> {
        let tmp = to.with_extension("stage");
        // Only the lease holder writes this staging name; its inode is never published twice.
        if tmp.try_exists()? {
            self.unlink(&tmp)?;
        }
        let file = self.fresh(&tmp)?;
        self.put(&file, 0, b)?;
        self.publish(&file, &tmp, to)
    }
    pub fn retire(&mut self, name: &Path) -> io::Result<()> {
        retire_name(self, &name.to_owned())
    }
}
