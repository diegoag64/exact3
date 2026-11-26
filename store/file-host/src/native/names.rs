use super::*;
#[cfg(test)]
use exact_store_faults::NativeOp;
use exact_store_files::{publish_name, retire_name, NativeNames};
#[cfg(test)]
use std::os::unix::fs::MetadataExt;
use std::os::unix::fs::OpenOptionsExt;

pub(super) fn fresh(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}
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

#[derive(Default)]
pub(super) struct Names {
    #[cfg(test)]
    pub events: Vec<NativeOp>,
    #[cfg(test)]
    pub fail_sync: bool,
    #[cfg(any(test, feature = "observe"))]
    pub io: Io,
}
impl NativeNames for Names {
    type Name = PathBuf;
    type Error = io::Error;
    fn sync_file(&mut self, name: &PathBuf) -> io::Result<()> {
        self.barrier(&OpenOptions::new().write(true).open(name)?)
    }
    fn rename(&mut self, from: &PathBuf, to: &PathBuf) -> io::Result<()> {
        #[cfg(any(test, feature = "observe"))]
        {
            self.io.renames += 1;
        }
        #[cfg(test)]
        self.events.push(NativeOp::Rename(
            fs::metadata(from)?.ino(),
            from.clone(),
            to.clone(),
        ));
        fs::rename(from, to)
    }
    fn sync_parent(&mut self, name: &PathBuf) -> io::Result<()> {
        self.directory(name.parent().ok_or(io::ErrorKind::InvalidInput)?)
    }
    fn unlink(&mut self, name: &PathBuf) -> io::Result<()> {
        #[cfg(test)]
        self.events.push(NativeOp::Unlink(name.clone()));
        fs::remove_file(name)
    }
}
impl Names {
    pub fn directory(&mut self, dir: &Path) -> io::Result<()> {
        #[cfg(any(test, feature = "observe"))]
        {
            self.io.directory_syncs += 1;
        }
        #[cfg(test)]
        self.events.push(NativeOp::Directory(dir.to_owned()));
        File::open(dir)?.sync_all()
    }
    pub fn barrier(&mut self, file: &File) -> io::Result<()> {
        #[cfg(any(test, feature = "observe"))]
        {
            self.io.sync_calls += 1;
        }
        #[cfg(test)]
        self.events.push(NativeOp::Sync(file.metadata()?.ino()));
        #[cfg(test)]
        self.check_sync()?;
        sync(file)
    }
    pub fn put(&mut self, file: &File, at: u64, b: &[u8]) -> io::Result<()> {
        #[cfg(any(test, feature = "observe"))]
        {
            self.io.write_calls += 1;
            self.io.write_bytes += b.len() as u64;
        }
        #[cfg(test)]
        self.events.push(NativeOp::Write(
            file.metadata()?.ino(),
            at as usize,
            b.to_vec(),
        ));
        file.write_all_at(b, at)
    }
    pub fn publish(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        publish_name(self, &from.to_owned(), &to.to_owned())
    }
    pub fn name_synced(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        self.rename(&from.to_owned(), &to.to_owned())?;
        self.directory(to.parent().ok_or(io::ErrorKind::InvalidInput)?)
    }
    pub fn bytes(&mut self, to: &Path, b: &[u8]) -> io::Result<()> {
        let tmp = to.with_extension("stage");
        // Only the lease holder writes this staging name; its inode is never published twice.
        match fs::remove_file(&tmp) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        self.put(&fresh(&tmp)?, 0, b)?;
        self.publish(&tmp, to)
    }
    pub fn retire(&mut self, name: &Path) -> io::Result<()> {
        retire_name(self, &name.to_owned())
    }
}
