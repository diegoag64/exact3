//! Completion is published last; warm admission reads metadata, never payload bytes, unless
//! the metadata disagrees: then the bytes settle it (`crate::install`).
use crate::{io, refuse, Files, Manifest, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File, Permissions},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
};

pub fn lock(cache: &Path) -> Result<File> {
    let lock = File::open(cache).map_err(io)?;
    lock.lock().map_err(io)?;
    Ok(lock)
}

pub fn write_tree(
    root: &Path,
    hash: &str,
    archive_bytes: u64,
    manifest: &Manifest,
    files: Files,
) -> Result<()> {
    let listed = serde_json::to_vec(manifest).map_err(io)?;
    let listed = ("manifest.json".to_string(), (listed, false));
    // Every mode is set, the manifest's too, so none is left to the umask.
    for (name, (content, exec)) in files.into_iter().chain([listed]) {
        let path = root.join(name);
        fs::create_dir_all(path.parent().expect("a payload has a parent")).map_err(io)?;
        fs::write(&path, content).map_err(io)?;
        fs::set_permissions(
            path,
            Permissions::from_mode(if exec { 0o755 } else { 0o644 }),
        )
        .map_err(io)?;
    }
    complete(root, root, hash, archive_bytes)
}

/// A file as its installer saw it. Every field is written with its true value, because a
/// toolchain before this one requires each and compares each. This one compares what a
/// faithful copy keeps beside the name and kind: the size, whether any executable bit is
/// set, and the modification time in whole seconds.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Stamp {
    bytes: u64,
    mode: u32,
    modified: (i64, i64),
    changed: (i64, i64),
    device: u64,
    inode: u64,
}
#[derive(Serialize, Deserialize)]
struct Complete {
    hash: String,
    archive_bytes: u64,
    files: BTreeMap<String, Stamp>,
}
fn stamps(root: &Path, dir: &Path, files: &mut BTreeMap<String, Stamp>) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(io)? {
        let path = entry.map_err(io)?.path();
        if path == root.join(".complete.json") {
            continue;
        }
        let m = fs::symlink_metadata(&path).map_err(io)?;
        if m.is_dir() {
            stamps(root, &path, files)?;
            continue;
        }
        let name = path
            .strip_prefix(root)
            .map_err(io)?
            .to_str()
            .ok_or_else(|| io("non-UTF-8 cache path"))?
            .to_string();
        if !m.is_file() {
            return Err(differs(&name, "is a link or special file"));
        }
        files.insert(
            name,
            Stamp {
                bytes: m.len(),
                mode: m.mode(),
                modified: (m.mtime(), m.mtime_nsec()),
                changed: (m.ctime(), m.ctime_nsec()),
                device: m.dev(),
                inode: m.ino(),
            },
        );
    }
    Ok(())
}
/// The marker of the files under `root`, written in the directory `at`.
fn complete(root: &Path, at: &Path, hash: &str, archive_bytes: u64) -> Result<()> {
    let mut files = BTreeMap::new();
    stamps(root, root, &mut files)?;
    fs::write(
        at.join(".complete.json"),
        serde_json::to_vec(&Complete {
            hash: hash.into(),
            archive_bytes,
            files,
        })
        .map_err(io)?,
    )
    .map_err(io)
}
/// A refusal that names the file, what differed and the remedy.
pub fn differs(name: &str, what: &str) -> crate::Refusal {
    let reason = format!("{name} {what}; remove this cache entry and launch again");
    refuse("toolchain.manifest-mismatch", reason)
}
/// Refuses the first name the entry holds and its pin lacks, or else the first it lacks.
fn names<A, B>(held: &BTreeMap<String, A>, pinned: &BTreeMap<String, B>) -> Result<()> {
    let extra = held.keys().find(|n| !pinned.contains_key(*n));
    let absent = pinned.keys().find(|n| !held.contains_key(*n));
    let first = extra.map(|n| (n, "is extra"));
    let first = first.or(absent.map(|n| (n, "is absent")));
    first.map_or(Ok(()), |(name, what)| Err(differs(name, what)))
}
/// A copy whose bytes were found as pinned is given a marker of its own files: written in a
/// stage and renamed into the entry, under the cache lock. A caller whose cache cannot be
/// written ignores the failure, and the entry is hashed again at its next launch.
pub fn restamp(root: &Path, hash: &str, archive_bytes: u64) -> Result<()> {
    let cache = root.parent().expect("an entry is in its cache");
    let (_lock, stage) = (lock(cache)?, stage(cache, hash)?);
    let made = complete(root, &stage, hash, archive_bytes);
    let from = stage.join(".complete.json");
    let moved = made.and_then(|()| fs::rename(from, root.join(".complete.json")).map_err(io));
    let _ = fs::remove_dir_all(stage);
    moved
}
/// The two callers that hold the cache lock admit an entry by its marker alone.
pub fn check(root: &Path, hash: &str) -> Result<()> {
    let changed = || differs("metadata", "changed");
    fast(root, hash)?.then_some(()).ok_or_else(changed)
}
/// The fast path: whether the marker is of this pin and every file is as the marker has it.
/// A marker that is not whole, a link or special file, and a name the marker lacks or the
/// entry lacks are refused here, before anything is hashed.
pub fn fast(root: &Path, hash: &str) -> Result<bool> {
    if !fs::symlink_metadata(root).map_err(io)?.is_dir()
        || !fs::symlink_metadata(root.join(".complete.json"))
            .is_ok_and(|m| m.is_file() && m.len() < 8 * 1024 * 1024)
    {
        return Err(refuse(
            "toolchain.incomplete-cache",
            "expected a regular completion marker in a directory; remove this entry and retry",
        ));
    }
    let bytes = fs::read(root.join(".complete.json")).map_err(|_| {
        refuse(
            "toolchain.incomplete-cache",
            "missing completion marker; remove this cache entry and retry",
        )
    })?;
    let marker: Complete =
        serde_json::from_slice(&bytes).map_err(|e| refuse("toolchain.incomplete-cache", e))?;
    let mut files = BTreeMap::new();
    stamps(root, root, &mut files)?;
    names(&files, &marker.files)?;
    let kept = |s: &Stamp| (s.bytes, s.mode & 0o111 != 0, s.modified.0);
    let (was, is) = (marker.files.values().map(kept), files.values().map(kept));
    Ok(marker.hash == hash && was.eq(is))
}

pub fn archive_bytes(root: &Path) -> Result<u64> {
    let m: Complete =
        serde_json::from_slice(&fs::read(root.join(".complete.json")).map_err(io)?).map_err(io)?;
    Ok(m.archive_bytes)
}

pub fn check_manifest(root: &Path, manifest: &crate::Manifest) -> Result<()> {
    let mut files = BTreeMap::new();
    stamps(root, root, &mut files)?;
    files.remove("manifest.json");
    names(&files, &manifest.files)?;
    for (name, expected) in &manifest.files {
        if files[name].bytes != expected.bytes {
            return Err(differs(name, "differs in size"));
        }
        if (files[name].mode & 0o111 != 0) != expected.executable {
            return Err(differs(name, "differs in mode"));
        }
    }
    Ok(())
}

const STAGE: &str = ".stage";
/// A stage is a fresh directory unique to the attempt: `create_dir` is exclusive, so a name
/// another thread or process holds is skipped, never shared.
pub fn stage(cache: &Path, hash: &str) -> Result<std::path::PathBuf> {
    let mut n = 0;
    loop {
        let stage = cache.join(format!(".{hash}.{}.{n}{STAGE}", std::process::id()));
        match fs::create_dir(&stage) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            created => return created.map(|()| stage).map_err(io),
        }
    }
}
/// The rename publishes a complete directory at once. An installer that loses the race to
/// another installer of the same pin succeeds once the winner's directory passes its check.
pub fn publish(stage: &Path, directory: &Path, hash: &str) -> Result<()> {
    match fs::rename(stage, directory) {
        Ok(()) => Ok(()),
        Err(_) if directory.try_exists().map_err(io)? => {
            let _ = fs::remove_dir_all(stage);
            check(directory, hash)
        }
        Err(e) => Err(io(e)),
    }
}
/// A crash between staging and publishing leaves a stage. A stage is written in seconds, so one
/// untouched for an hour has no writer; the next fetching install removes it.
pub fn sweep(cache: &Path) -> Result<()> {
    for entry in fs::read_dir(cache).map_err(io)? {
        let entry = entry.map_err(io)?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let stale = entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|age| age.as_secs() > 3600));
        if name.starts_with('.') && name.ends_with(STAGE) && stale {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    Ok(())
}
