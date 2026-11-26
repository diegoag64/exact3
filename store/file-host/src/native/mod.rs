//! Explicit creation and lookup of a format 2 partition.
use super::*;
use crate::disk::{claim, file_error};
use exact_store_files::{FileLayer, Refusal as FileError};
use exact_store_web::native::{
    change_header, manifest_files, read_selector, read_slot, selector_bytes, slot_bytes, Group,
    Selector, Slot, UNIT,
};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io,
    os::unix::fs::FileExt,
    path::PathBuf,
    rc::Rc,
};
mod log;
mod names;
mod volume;
use names::{fresh, Names};
pub(crate) use volume::Volume;

fn damage(s: &str) -> Refusal {
    Refusal::CannotRecover(s.into())
}
fn missing(e: io::Error) -> Refusal {
    if e.kind() == io::ErrorKind::NotFound {
        damage("required native partition file is missing")
    } else {
        host_error(e)
    }
}
fn data_error(e: Refusal) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e)
}
fn active_path(path: &Path, s: Selector) -> PathBuf {
    path.join(format!("{:032x}", s.incarnation))
}
fn legacy_version(dir: &Path) -> Result<Option<u32>, Refusal> {
    for n in ["0", "1"] {
        let file = match File::open(dir.join(n)) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(host_error(e)),
        };
        let mut b = [0; 16];
        if file.read_at(&mut b, 0).map_err(host_error)? == 16 && &b[..8] == b"ExBS\r\n\x1a\0" {
            return Ok(Some(u16::from_le_bytes([b[8], b[9]]) as u32));
        }
    }
    Ok(None)
}
pub(super) fn legacy_guard(dir: &Path) -> Result<(), Refusal> {
    if let Some(parent) = dir
        .parent()
        .filter(|_| dir.file_name().is_some_and(|n| n.len() == 32))
    {
        match fs::read(parent.join("selector")) {
            Ok(bytes) if read_selector(&bytes).is_ok_and(|s| active_path(parent, s) == dir) => {
                return Err(Refusal::UnsupportedFormat { version: 2 })
            }
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(host_error(e)),
            _ => {}
        }
    }
    let version = legacy_version(dir)?;
    if dir.join("selector").try_exists().map_err(host_error)? || version == Some(2) {
        return Err(Refusal::UnsupportedFormat { version: 2 });
    }
    if version.is_none() {
        // An interrupted creation or lost selector can leave just its incarnation directory.
        for entry in fs::read_dir(dir).map_err(host_error)? {
            let entry = entry.map_err(host_error)?;
            let name = entry.file_name();
            if name.to_str().is_some_and(|s| {
                s.len() == 32
                    && s.bytes()
                        .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
            }) && entry.file_type().map_err(host_error)?.is_dir()
            {
                return Err(damage("incarnation directory has no partition selector"));
            }
        }
    }
    Ok(())
}
pub struct NativeDirectory {
    partition: u128,
    options: Options,
}

impl NativeDirectory {
    pub fn new(partition: u128, options: Options) -> Self {
        Self { partition, options }
    }
    fn selected(&self, path: &Path) -> Result<Selector, Refusal> {
        if let Some(version) = legacy_version(path)? {
            return Err(Refusal::UnsupportedFormat { version });
        }
        let bytes = fs::read(path.join("selector")).map_err(missing)?;
        let s = read_selector(&bytes)?;
        if s.partition != self.partition {
            return Err(damage("selector names a different partition"));
        }
        Ok(s)
    }
    pub fn active(&self, path: &Path) -> Result<PathBuf, Refusal> {
        Ok(active_path(path, self.selected(path)?))
    }
    fn lock(&self, path: &Path) -> Result<File, Refusal> {
        // The partition directory inode stays in place across every incarnation.
        let fd = File::open(path).map_err(missing)?;
        claim(&fd)?;
        Ok(fd)
    }
    pub fn create(&self, path: &Path, incarnation: u128, epoch: Epoch) -> Result<Handle, Refusal> {
        exact_store_web::native::validate_options::<Locked>(&self.options)?;
        if let Some(version) = legacy_version(path)? {
            return Err(Refusal::UnsupportedFormat { version });
        }
        // The caller supplies an existing parent. Sync it even when retrying a mkdir.
        if !path.try_exists().map_err(host_error)? {
            fs::create_dir(path).map_err(host_error)?;
        }
        let lease = self.lock(path)?;
        if let Some(parent) = path.parent() {
            Names::default().directory(parent).map_err(host_error)?;
        }
        if fs::read_dir(path).map_err(host_error)?.next().is_some() {
            return Err(damage(
                "explicit creation requires an empty partition directory",
            ));
        }
        let s = Selector {
            partition: self.partition,
            incarnation,
            epoch,
        };
        self.initialize(path, s, lease)
    }
    fn initialize(&self, path: &Path, s: Selector, lease: File) -> Result<Handle, Refusal> {
        let active = active_path(path, s);
        fs::create_dir(&active).map_err(host_error)?;
        let mut names = Names::default();
        names.directory(path).map_err(host_error)?;
        names
            .bytes(&active.join("0"), &vec![0; 4 * UNIT])
            .map_err(host_error)?;
        let volume = Volume::blank(active, s, lease)?;
        let handle = self.attach(volume, s.epoch)?;
        names
            .bytes(&path.join("selector"), &selector_bytes(s))
            .map_err(host_error)?;
        Ok(handle)
    }
    fn attach(&self, v: Volume, epoch: Epoch) -> Result<Handle, Refusal> {
        let active = v.dir.clone();
        let disk = Disk::Two(Rc::new(RefCell::new(v)));
        let h = Directory::with_options(self.options).open_disk(disk, &active, epoch)?;
        h.disk.head()?;
        Ok(h)
    }
}

impl StoreDirectory for NativeDirectory {
    type Handle = Handle;
    fn open(&self, path: &Path, epoch: Epoch) -> Result<Handle, Refusal> {
        let lease = self.lock(path)?;
        let mut s = self.selected(path)?;
        if epoch < s.epoch {
            return Err(Refusal::Superseded {
                requested: epoch,
                recorded: s.epoch,
            });
        }
        let v = Volume::load(active_path(path, s), s, lease)?;
        let handle = self.attach(v, epoch)?;
        if s.epoch != epoch {
            s.epoch = epoch;
            Names::default()
                .bytes(&path.join("selector"), &selector_bytes(s))
                .map_err(host_error)?;
        }
        Ok(handle)
    }
    fn close(&self, h: Handle) -> Result<(), Refusal> {
        h.disk.seal()?;
        drop(h);
        Ok(())
    }
    fn destroy(&self, path: &Path) -> Result<(), Refusal> {
        let lease = self.lock(path)?;
        let old = self.selected(path)?;
        let active = active_path(path, old);
        let verified = Volume::load(active.clone(), old, lease.try_clone().map_err(host_error)?)?;
        drop(verified);
        let mut incarnation = old.incarnation.checked_add(1).ok_or(Refusal::Full)?;
        while active_path(path, Selector { incarnation, ..old })
            .try_exists()
            .map_err(host_error)?
        {
            incarnation = incarnation.checked_add(1).ok_or(Refusal::Full)?;
        }
        let h = self.initialize(
            path,
            Selector {
                incarnation,
                epoch: 0,
                ..old
            },
            lease,
        )?;
        let mut names = Names::default();
        for e in fs::read_dir(&active).map_err(host_error)? {
            names
                .retire(&e.map_err(host_error)?.path())
                .map_err(host_error)?;
        }
        fs::remove_dir(active).map_err(host_error)?;
        names.directory(path).map_err(host_error)?;
        drop(h);
        Ok(())
    }
}

#[cfg(test)]
mod cuts_tests;
