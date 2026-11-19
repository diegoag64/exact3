use crate::{io, refuse, Result};
use rustix::{
    fd::AsFd,
    fs::{openat, statat, AtFlags, FileType, Mode, OFlags, CWD},
    io::Errno,
};
use std::{
    fs::{self, File, Metadata},
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

pub fn directory(parent: impl AsFd, name: &Path) -> Result<File> {
    openat(
        parent,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map(File::from)
    .map_err(|error| {
        refuse(
            "toolchain.origin-invalid",
            format!("use a real directory for {}: {error}", name.display()),
        )
    })
}

pub(crate) fn regular(
    parent: impl AsFd,
    name: &Path,
    unavailable: &'static str,
    invalid: &'static str,
) -> Result<(File, Metadata)> {
    let wrong_type = || {
        refuse(
            invalid,
            format!("use a regular file for {}", name.display()),
        )
    };
    let seen =
        statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW).map_err(|e| refuse(unavailable, e))?;
    if FileType::from_raw_mode(seen.st_mode) != FileType::RegularFile {
        return Err(wrong_type());
    }
    let file = openat(
        parent,
        name,
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map(File::from)
    .map_err(|e| {
        refuse(
            if e == Errno::LOOP {
                invalid
            } else {
                unavailable
            },
            e,
        )
    })?;
    let metadata = file.metadata().map_err(|e| refuse(unavailable, e))?;
    if !metadata.is_file() {
        return Err(wrong_type());
    }
    Ok((file, metadata))
}

pub(crate) fn read_app(path: &Path) -> Result<(Vec<u8>, Metadata)> {
    let (mut file, metadata) =
        regular(CWD, path, "toolchain.app-invalid", "toolchain.app-invalid")?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(io)?;
    Ok((bytes, metadata))
}

pub(crate) fn resolve_cache(path: &Path) -> Result<(PathBuf, PathBuf)> {
    let absolute = std::path::absolute(path).map_err(io)?;
    let mut existing = absolute.as_path();
    let mut suffix = Vec::new();
    let canonical = loop {
        match fs::canonicalize(existing) {
            Ok(path) => break path,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if fs::symlink_metadata(existing).is_ok() {
                    return Err(refuse(
                        "toolchain.cache-invalid",
                        "repair the dangling directory path",
                    ));
                }
                let leaf = existing
                    .file_name()
                    .ok_or_else(|| io("use a directory path"))?;
                suffix.push(leaf);
                existing = existing
                    .parent()
                    .ok_or_else(|| io("use a directory path"))?;
            }
            Err(e) => return Err(io(e)),
        }
    };
    if !canonical.is_dir() {
        return Err(refuse(
            "toolchain.cache-invalid",
            "use a directory, not a file",
        ));
    }
    let mut resolved = canonical.clone();
    resolved.extend(suffix.into_iter().rev());
    Ok((resolved, canonical))
}

/// Directories as `separate` resolved them, in the order given. Every later open goes
/// through these paths, never the spelling the operator gave.
pub struct Places(Vec<Place>);
type Place = (PathBuf, Option<(u64, u64)>);

impl Places {
    pub fn path(&self, index: usize) -> &Path {
        &self.0[index].0
    }

    /// Refuses when a resolved path no longer names the directory that was checked. Run
    /// immediately before the first write that depends on the check.
    pub fn confirm(&self) -> Result<()> {
        let same = |(path, seen): &Place| seen.is_none() || identity(path).ok() == *seen;
        let changed = || refuse("toolchain.directory-changed", CHANGED);
        self.0.iter().all(same).then_some(()).ok_or_else(changed)
    }
}

pub(crate) const CHANGED: &str = "retry with directories no other writer can move: one this command checked was replaced while it ran";

fn identity(path: &Path) -> std::io::Result<(u64, u64)> {
    fs::metadata(path).map(|meta| (meta.dev(), meta.ino()))
}

/// Refuses two directories that are one directory, or one inside the other, by the device
/// and inode of each ancestor. `nested` names the one (outer, inner) pair that may nest.
pub fn separate(directories: &[&Path], nested: Option<(usize, usize)>) -> Result<Places> {
    let mut places = Vec::new();
    for path in directories {
        let (resolved, existing) = resolve_cache(path)?;
        let line = existing
            .ancestors()
            .map(identity)
            .collect::<std::io::Result<Vec<_>>>()
            .map_err(io)?;
        places.push((resolved == existing, line, resolved));
    }
    for (outer, (exists, line, _)) in places.iter().enumerate() {
        for (inner, (_, other, _)) in places.iter().enumerate() {
            let holds = *exists && other.contains(&line[0]);
            if outer != inner && holds && nested != Some((outer, inner)) {
                return Err(refuse(
                    "toolchain.directory-overlap",
                    "use separate directories: no two of the origin, pack, signer, qualification, cache and app directories may be the same or nested, except a cache under its app",
                ));
            }
        }
    }
    let seen = |place: (bool, Vec<(u64, u64)>, PathBuf)| (place.2, place.0.then_some(place.1[0]));
    Ok(Places(places.into_iter().map(seen).collect()))
}
