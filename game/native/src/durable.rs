//! The window host's directory-backed whole-blob store.
use exact_game_durable::{Refusal, Step, Store};
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const TEMP: &str = ".exact-tmp-";
const LOCK: &str = ".exact-lock";
const BLOB: &str = "blob-";

/// A directory-backed store. Opening it removes temporary files left by stopped puts.
/// A put creates a sibling, writes it, calls `File::sync_all`, renames it over the blob,
/// then attempts the platform's directory sync. On the pinned Rust, sync uses
/// `F_FULLFSYNC` on macOS and `fsync` on Linux; Windows has no directory sync through
/// `File`. A replacement already renamed into place is committed even when that last
/// barrier is unavailable. Concurrent successful puts are whole and the last rename wins.
pub struct DirectoryStore {
    dir: PathBuf,
    lock: File,
    #[cfg(debug_assertions)]
    seed: Option<DirectorySeed>,
    writer: Writer,
}

/// Deliberately broken directory operations retained for the acceptance check.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirectorySeed {
    CleanupUnlocked,
    ParentFlushFailsOnce,
    RelativeUnresolved,
    SkipParentFlush,
    SkipMissingDropFlush,
    WriteInPlace,
    DoneAtWrite,
    DirectoryOpenFails,
    DirectoryOpenFailureReturned,
    FullAt(Step),
}

#[derive(Default)]
pub(crate) struct Writer {
    #[cfg(debug_assertions)]
    stop: Option<Step>,
    #[cfg(debug_assertions)]
    seed: Option<DirectorySeed>,
    #[cfg(debug_assertions)]
    steps: Vec<Step>,
}

impl Writer {
    #[cfg(debug_assertions)]
    pub(crate) fn seeded(seed: Option<DirectorySeed>, stop: Option<Step>) -> Self {
        Self {
            stop,
            seed,
            steps: vec![],
        }
    }

    fn stopped(&self, _step: Step) -> Result<(), Refusal> {
        #[cfg(debug_assertions)]
        if self.stop == Some(_step) {
            return Err(Refusal::Fault);
        }
        Ok(())
    }

    fn full(&self, _step: Step, _size: usize) -> Result<(), Refusal> {
        #[cfg(debug_assertions)]
        if self.seed == Some(DirectorySeed::FullAt(_step)) {
            return Err(Refusal::Quota { size: _size });
        }
        Ok(())
    }

    fn record(&mut self, _step: Step) {
        #[cfg(debug_assertions)]
        self.steps.push(_step);
    }

    fn sync_dir(&self, path: &Path, size: usize) -> Result<(), Refusal> {
        #[cfg(debug_assertions)]
        if matches!(
            self.seed,
            Some(DirectorySeed::DirectoryOpenFails | DirectorySeed::DirectoryOpenFailureReturned)
        ) {
            return Err(Refusal::Unavailable);
        }
        sync_directory(path).map_err(|e| refused(e, size))
    }

    pub(crate) fn replace(
        &mut self,
        path: &Path,
        bytes: &[u8],
        mut through: impl FnMut(Step),
    ) -> Result<(), Refusal> {
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        through(Step::TemporaryWrite);
        self.stopped(Step::TemporaryWrite)?;
        self.full(Step::TemporaryWrite, bytes.len())?;
        #[cfg(debug_assertions)]
        if self.seed == Some(DirectorySeed::WriteInPlace) {
            let mut file = OpenOptions::new()
                .write(true)
                .open(path)
                .map_err(|e| refused(e, bytes.len()))?;
            file.write_all(&bytes[..bytes.len() / 2])
                .map_err(|e| refused(e, bytes.len()))?;
            through(Step::FileFlush);
            return self.stopped(Step::FileFlush);
        }
        let mut temporary = None;
        for attempt in 0..1024 {
            let candidate = parent.join(format!("{TEMP}{}-{attempt}", std::process::id()));
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(file) => {
                    temporary = Some((candidate, file));
                    break;
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(refused(error, bytes.len())),
            }
        }
        let (temporary, mut file) = temporary.ok_or(Refusal::Unavailable)?;
        let result = (|| {
            file.write_all(bytes).map_err(|e| refused(e, bytes.len()))?;
            self.record(Step::TemporaryWrite);
            #[cfg(debug_assertions)]
            if self.seed == Some(DirectorySeed::DoneAtWrite) {
                return Ok(());
            }
            through(Step::FileFlush);
            self.stopped(Step::FileFlush)?;
            self.full(Step::FileFlush, bytes.len())?;
            file.sync_all().map_err(|e| refused(e, bytes.len()))?;
            self.record(Step::FileFlush);
            through(Step::Rename);
            self.stopped(Step::Rename)?;
            self.full(Step::Rename, bytes.len())?;
            fs::rename(&temporary, path).map_err(|e| refused(e, bytes.len()))?;
            self.record(Step::Rename);
            through(Step::DirectoryFlush);
            self.stopped(Step::DirectoryFlush)?;
            let synced = self
                .full(Step::DirectoryFlush, bytes.len())
                .and_then(|()| self.sync_dir(parent, bytes.len()));
            if synced.is_ok() {
                self.record(Step::DirectoryFlush);
            }
            #[cfg(debug_assertions)]
            if self.seed == Some(DirectorySeed::DirectoryOpenFailureReturned) {
                return synced;
            }
            Ok(())
        })();
        if result.is_err() && result != Err(Refusal::Fault) {
            let _ = fs::remove_file(temporary);
        }
        result
    }
}

#[cfg(target_os = "windows")]
fn sync_directory(_: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn sync_directory(path: &Path) -> io::Result<()> {
    File::open(path).and_then(|file| file.sync_all())
}

impl DirectoryStore {
    pub fn open(dir: impl AsRef<Path>) -> Result<Self, Refusal> {
        Self::open_inner(dir.as_ref(), None, || {})
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn open_seeded(dir: impl AsRef<Path>, seed: DirectorySeed) -> Result<Self, Refusal> {
        Self::open_inner(dir.as_ref(), Some(seed), || {})
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn open_through(dir: impl AsRef<Path>, at_lock: impl FnOnce()) -> Result<Self, Refusal> {
        Self::open_inner(dir.as_ref(), None, at_lock)
    }

    fn open_inner(
        dir: &Path,
        _seed: Option<DirectorySeed>,
        at_lock: impl FnOnce(),
    ) -> Result<Self, Refusal> {
        #[cfg(debug_assertions)]
        let unresolved = _seed == Some(DirectorySeed::RelativeUnresolved);
        #[cfg(not(debug_assertions))]
        let unresolved = false;
        let dir = if dir.is_absolute() || unresolved {
            dir.to_owned()
        } else {
            std::env::current_dir()
                .map_err(|error| refused(error, 0))?
                .join(dir)
        };
        let mut writer = Writer::default();
        #[cfg(debug_assertions)]
        {
            writer.seed = _seed;
        }
        create_durable(&dir, _seed, &mut writer)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(LOCK))
            .map_err(|e| refused(e, 0))?;
        at_lock();
        if _seed != Some(DirectorySeed::CleanupUnlocked) {
            lock.lock().map_err(|e| refused(e, 0))?;
        }
        let mut removed = false;
        for entry in fs::read_dir(&dir).map_err(|e| refused(e, 0))? {
            let entry = entry.map_err(|e| refused(e, 0))?;
            if entry.file_name().to_string_lossy().starts_with(TEMP) {
                fs::remove_file(entry.path()).map_err(|e| refused(e, 0))?;
                removed = true;
            }
        }
        let store = Self {
            dir,
            lock,
            #[cfg(debug_assertions)]
            seed: _seed,
            writer,
        };
        if removed {
            store.writer.sync_dir(&store.dir, 0)?;
        }
        if _seed != Some(DirectorySeed::CleanupUnlocked) {
            store.lock.unlock().map_err(|e| refused(e, 0))?;
        }
        Ok(store)
    }

    pub fn directory(&self) -> &Path {
        &self.dir
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(file_name(name))
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn stopping(mut self, step: Step) -> Self {
        self.writer.stop = Some(step);
        self
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn seeded(mut self, seed: DirectorySeed) -> Self {
        self.seed = Some(seed);
        self.writer.seed = Some(seed);
        self
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn steps(&self) -> &[Step] {
        &self.writer.steps
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn take_steps(&mut self) -> Vec<Step> {
        std::mem::take(&mut self.writer.steps)
    }

    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn put_through(
        &mut self,
        name: &str,
        bytes: &[u8],
        through: impl FnMut(Step),
    ) -> Result<(), Refusal> {
        self.put_inner(name, bytes, through)
    }

    fn put_inner(
        &mut self,
        name: &str,
        bytes: &[u8],
        through: impl FnMut(Step),
    ) -> Result<(), Refusal> {
        exact_game_durable::valid_name(name)?;
        self.lock.lock().map_err(|e| refused(e, bytes.len()))?;
        let path = self.path(name);
        let written = self.writer.replace(&path, bytes, through);
        let unlocked = self.lock.unlock().map_err(|e| refused(e, bytes.len()));
        match written {
            Ok(()) => Ok(()),
            Err(error) => {
                let _ = unlocked;
                Err(error)
            }
        }
    }
}

impl Store for DirectoryStore {
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), Refusal> {
        self.put_inner(name, bytes, |_| {})
    }

    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, Refusal> {
        exact_game_durable::valid_name(name)?;
        match fs::read(self.path(name)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(refused(error, 0)),
        }
    }

    fn drop(&mut self, name: &str) -> Result<(), Refusal> {
        exact_game_durable::valid_name(name)?;
        self.lock.lock().map_err(|e| refused(e, 0))?;
        let removed = match fs::remove_file(self.path(name)) {
            Ok(()) => self
                .writer
                .sync_dir(&self.dir, 0)
                .map(|()| self.writer.record(Step::DirectoryFlush)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                #[cfg(debug_assertions)]
                if self.seed == Some(DirectorySeed::SkipMissingDropFlush) {
                    return self.lock.unlock().map_err(|e| refused(e, 0));
                }
                self.writer
                    .sync_dir(&self.dir, 0)
                    .map(|()| self.writer.record(Step::DirectoryFlush))
            }
            Err(error) => Err(refused(error, 0)),
        };
        let unlocked = self.lock.unlock().map_err(|e| refused(e, 0));
        removed.and(unlocked)
    }

    fn names(&self) -> Result<Vec<String>, Refusal> {
        let mut names = vec![];
        for entry in fs::read_dir(&self.dir).map_err(|e| refused(e, 0))? {
            let entry = entry.map_err(|e| refused(e, 0))?;
            if entry.file_type().map_err(|e| refused(e, 0))?.is_file() {
                if let Some(name) = logical_name(&entry.file_name()) {
                    names.push(name);
                }
            }
        }
        names.sort_unstable();
        Ok(names)
    }
}

fn file_name(name: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(BLOB.len() + 2 * name.len());
    out.push_str(BLOB);
    for byte in name.bytes() {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 15)]));
    }
    out
}

fn logical_name(file: &OsStr) -> Option<String> {
    let file = file.to_str()?;
    let hex = file.strip_prefix(BLOB)?;
    if hex.len() % 2 != 0 {
        return None;
    }
    let byte = |at: usize| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok();
    let bytes: Option<Vec<u8>> = (0..hex.len()).step_by(2).map(byte).collect();
    let name = String::from_utf8(bytes?).ok()?;
    (exact_game_durable::valid_name(&name).is_ok() && file_name(&name) == file).then_some(name)
}

fn create_durable(
    dir: &Path,
    _seed: Option<DirectorySeed>,
    writer: &mut Writer,
) -> Result<(), Refusal> {
    let mut absent = vec![];
    let mut at = dir;
    while !at.exists() {
        absent.push(at.to_owned());
        at = at.parent().ok_or(Refusal::Unavailable)?;
    }
    #[cfg(debug_assertions)]
    let created = !absent.is_empty();
    for path in absent.into_iter().rev() {
        match fs::create_dir(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(refused(error, 0)),
        }
    }
    #[cfg(debug_assertions)]
    if created && _seed == Some(DirectorySeed::ParentFlushFailsOnce) {
        return Err(Refusal::Fault);
    }
    #[cfg(debug_assertions)]
    if _seed == Some(DirectorySeed::SkipParentFlush) {
        return Ok(());
    }
    let mut path = dir;
    while let Some(parent) = path.parent() {
        writer.sync_dir(parent, 0)?;
        writer.record(Step::ParentDirectoryFlush);
        path = parent;
    }
    Ok(())
}

fn refused(error: io::Error, size: usize) -> Refusal {
    match error.raw_os_error() {
        Some(28 | 69 | 122) => Refusal::Quota { size },
        _ => Refusal::Unavailable,
    }
}
