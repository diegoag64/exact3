//! Completion is published last; warm admission reads metadata, never payload bytes.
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
    for (name, (content, exec)) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().expect("a payload has a parent")).map_err(io)?;
        fs::write(&path, content).map_err(io)?;
        fs::set_permissions(
            path,
            Permissions::from_mode(if exec { 0o755 } else { 0o644 }),
        )
        .map_err(io)?;
    }
    fs::write(
        root.join("manifest.json"),
        serde_json::to_vec(manifest).map_err(io)?,
    )
    .map_err(io)?;
    complete(root, hash, archive_bytes)
}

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
        if !m.is_file() {
            return Err(refuse(
                "toolchain.manifest-mismatch",
                "cache contains a link or special file",
            ));
        }
        let name = path
            .strip_prefix(root)
            .map_err(io)?
            .to_str()
            .ok_or_else(|| io("non-UTF-8 cache path"))?
            .to_string();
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
pub fn complete(root: &Path, hash: &str, archive_bytes: u64) -> Result<()> {
    let mut files = BTreeMap::new();
    stamps(root, root, &mut files)?;
    fs::write(
        root.join(".complete.json"),
        serde_json::to_vec(&Complete {
            hash: hash.into(),
            archive_bytes,
            files,
        })
        .map_err(io)?,
    )
    .map_err(io)
}
pub fn check(root: &Path, hash: &str) -> Result<()> {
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
    let recorded: Complete =
        serde_json::from_slice(&bytes).map_err(|e| refuse("toolchain.incomplete-cache", e))?;
    let mut files = BTreeMap::new();
    stamps(root, root, &mut files)?;
    if recorded.hash != hash || recorded.files != files {
        return Err(refuse(
            "toolchain.manifest-mismatch",
            "cached metadata changed; remove this cache entry and retry",
        ));
    }
    Ok(())
}

pub fn archive_bytes(root: &Path) -> Result<u64> {
    let m: Complete =
        serde_json::from_slice(&fs::read(root.join(".complete.json")).map_err(io)?).map_err(io)?;
    Ok(m.archive_bytes)
}

pub fn check_manifest(root: &Path, manifest: &crate::Manifest) -> Result<()> {
    let mut files = BTreeMap::new();
    stamps(root, root, &mut files)?;
    if files.len() != manifest.files.len() + 1 || !files.contains_key("manifest.json") {
        return Err(refuse(
            "toolchain.manifest-mismatch",
            "installed file set differs from the archive",
        ));
    }
    for (name, expected) in &manifest.files {
        let actual = files
            .get(name)
            .ok_or_else(|| refuse("toolchain.manifest-mismatch", name))?;
        if actual.bytes != expected.bytes || (actual.mode & 0o111 != 0) != expected.executable {
            return Err(refuse("toolchain.manifest-mismatch", name));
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
