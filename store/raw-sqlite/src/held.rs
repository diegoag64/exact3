//! Process-wide POSIX per-inode lock guard (recorded OS-ownership exception to P12;
//! LLP 1198 D2).
//!
//! POSIX `fcntl` advisory record locks belong to the process per inode: closing any file
//! descriptor on that inode drops every lock the process holds on it
//! (<https://www.sqlite.org/howtocorrupt.html> §2.2.1). A file is therefore open here or
//! reserved for another SQLite library in the same process, never both.

use std::{
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

/// Why a database file could not be opened or reserved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Reserved for another SQLite library in this process.
    Reserved,
    /// Open through a connection of this crate.
    Open,
    /// File was absent and could not be created.
    Create(String),
}

enum Hold {
    Reserved,
    Open(usize),
}

struct Entry {
    serial: u64,
    name: PathBuf,
    identity: Option<(u64, u64)>,
    hold: Hold,
}

struct Files {
    entries: Vec<Entry>,
    next: u64,
}

static FILES: Mutex<Files> = Mutex::new(Files {
    entries: Vec::new(),
    next: 0,
});

fn files() -> MutexGuard<'static, Files> {
    FILES.lock().unwrap_or_else(|e| e.into_inner())
}

fn canonical_name(path: &Path) -> PathBuf {
    match (path.parent().map(std::fs::canonicalize), path.file_name()) {
        (Some(Ok(parent)), Some(leaf)) => parent.join(leaf),
        _ => path.to_path_buf(),
    }
}

fn identity(path: &Path) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::symlink_metadata(path).ok()?;
        Some((meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

impl Files {
    fn find(&mut self, path: &Path) -> (PathBuf, Option<usize>) {
        let name = canonical_name(path);
        let id = identity(&name);
        let found = self
            .entries
            .iter()
            .position(|entry| match (entry.identity, id) {
                (Some(held), Some(asked)) => held == asked,
                _ => entry.name == name,
            });
        (name, found)
    }

    fn insert(&mut self, name: PathBuf, hold: Hold) -> Result<(u64, bool), Refused> {
        let mut existed = std::fs::symlink_metadata(&name).is_ok();
        if !existed {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&name)
            {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => existed = true,
                Err(e) => return Err(Refused::Create(format!("{}: {e}", name.display()))),
            }
        }
        self.next += 1;
        let id = identity(&name);
        self.entries.push(Entry {
            serial: self.next,
            name,
            identity: id,
            hold,
        });
        Ok((self.next, existed))
    }

    fn remove(&mut self, serial: u64) {
        self.entries.retain(|entry| entry.serial != serial);
    }
}

/// Reserve `path` for another SQLite library in this process until [`Reservation`] drops.
pub fn reserve(path: &Path) -> Result<Reservation, Refused> {
    let mut files = files();
    match files.find(path) {
        (_, Some(at)) => Err(match files.entries[at].hold {
            Hold::Reserved => Refused::Reserved,
            Hold::Open(_) => Refused::Open,
        }),
        (name, None) => {
            let (serial, existed) = files.insert(name, Hold::Reserved)?;
            Ok(Reservation { serial, existed })
        }
    }
}

/// Guard holding a file reservation until dropped.
#[derive(Debug)]
pub struct Reservation {
    serial: u64,
    existed: bool,
}

impl Reservation {
    pub fn existed(&self) -> bool {
        self.existed
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        files().remove(self.serial);
    }
}

pub(crate) struct Count(Mutex<Option<u64>>);

pub(crate) fn open(path: &Path) -> Result<Count, Refused> {
    let mut files = files();
    let serial = match files.find(path) {
        (_, Some(at)) => {
            let entry = &mut files.entries[at];
            match &mut entry.hold {
                Hold::Reserved => return Err(Refused::Reserved),
                Hold::Open(count) => *count += 1,
            }
            entry.serial
        }
        (name, None) => files.insert(name, Hold::Open(1))?.0,
    };
    Ok(Count(Mutex::new(Some(serial))))
}

impl Count {
    pub(crate) fn release(&self) {
        let Some(serial) = self.0.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return;
        };
        let mut files = files();
        let Some(at) = files.entries.iter().position(|e| e.serial == serial) else {
            return;
        };
        if let Hold::Open(count) = &mut files.entries[at].hold {
            *count -= 1;
            if *count == 0 {
                files.remove(serial);
            }
        }
    }
}

impl Drop for Count {
    fn drop(&mut self) {
        self.release();
    }
}
