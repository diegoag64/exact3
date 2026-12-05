use super::*;
use rustix::fs::{open, Mode, OFlags};
use std::{borrow::Cow, collections::BTreeSet};

pub(super) const ANCESTOR_PENDING: &str = ".exact-ancestor-pending";
pub(super) const ANCESTOR_PUBLISHED: &str = ".exact-ancestor-published";
pub(super) const MARKER_DRAFT_PREFIX: &str = ".exact-ancestor-marker-";
const MARKER: &[u8] = b"exact-native-ancestor-v1\n";

impl NativeDirectory {
    /// Publishes missing parents and establishes durability of the immediate parent.
    pub fn prepare_parent(&self, path: &Path) -> Result<(), Refusal> {
        let pending = self.pending_ancestors(path, None)?;
        for ancestor in &pending {
            self.publish_ancestor(ancestor)?;
        }
        let parent = Lease::parent(path).canonicalize().map_err(host_error)?;
        if parent.parent().is_some() && !pending.contains(&parent) {
            self.publish_ancestor(&parent)?;
        }
        Ok(())
    }

    fn pending_ancestors(
        &self,
        path: &Path,
        alias: Option<&Path>,
    ) -> Result<Vec<PathBuf>, Refusal> {
        let absolute = std::path::absolute(alias.unwrap_or(path)).map_err(host_error)?;
        let mut pending = if alias.is_some() {
            pending_from(&absolute, &mut self.names())?
        } else {
            pending_from(Lease::parent(&absolute), &mut self.names())?
        };
        // Creation handles the final partition under its own lease.
        pending.retain(|ancestor| ancestor != path);
        Ok(pending)
    }

    pub(super) fn recover_ancestors(
        &self,
        path: &Path,
        alias: Option<&Path>,
    ) -> Result<(), Refusal> {
        for ancestor in self.pending_ancestors(path, alias)? {
            self.publish_ancestor(&ancestor)?;
        }
        Ok(())
    }

    pub(super) fn publication_namespace(
        &self,
        path: &Path,
        alias: Option<&Path>,
        namespace: Option<Lease>,
        wait: bool,
    ) -> Result<Lease, Refusal> {
        let pending = self.pending_ancestors(path, alias)?;
        if pending.is_empty() {
            if let Some(namespace) = namespace {
                return Ok(namespace);
            }
        }
        drop(namespace);
        for ancestor in pending {
            self.publish_ancestor(&ancestor)?;
        }
        Lease::namespace(path, wait)
    }

    /// Publishes `path` under its containing directory's lock. A present directory, marked
    /// or not, is moved to a staging name and back under its marker before the containing
    /// directory's sync: a failed earlier sync can leave its entry cached and unmarked, and
    /// only a change to that entry makes the next sync write it. A present unmarked
    /// directory holding the witness a completed publication leaves is not moved.
    fn publish_ancestor(&self, path: &Path) -> Result<(), Refusal> {
        let _namespace = Lease::namespace(path, false)?;
        let mut names = self.names();
        let present = names.exists(path).map_err(host_error)?;
        let staged = if present {
            if !verified_marker(path, &mut names)? {
                if marked_stage(&publication_stage(path, &mut names)?, &mut names)? {
                    return Err(damage(
                        "a marked staging directory is hidden by the final name; move the final directory aside before retrying",
                    ));
                }
                // The containing directory's sync that the witness follows wrote this entry.
                if verified_file(&path.join(ANCESTOR_PUBLISHED), &mut names)? {
                    return Ok(());
                }
            }
            recovery_destination(path, &mut names)?
        } else {
            publication_stage(path, &mut names)?
        };
        let leased = if present { path } else { &staged };
        let staged_present = !present && names.exists(leased).map_err(host_error)?;
        if !present && !staged_present {
            names.mkdir(leased).map_err(host_error)?;
        }
        let _ancestor = claim_directory(leased, &mut names)?;
        if staged_present && staged == staging(path)? {
            names.read(&staged).map_err(host_error)?;
            let marked = verified_marker(&staged, &mut names)?;
            staged_entries(fs::read_dir(&staged).map_err(host_error)?, marked)?;
        }
        // The marker replaces the witness's name only where nothing foreign holds it.
        verified_file(&leased.join(ANCESTOR_PUBLISHED), &mut names)?;
        mark_publication(leased, &mut names)?;
        if present {
            names
                .rename(&path.to_owned(), &staged)
                .map_err(host_error)?;
        }
        let path = path.to_owned();
        names.rename(&staged, &path).map_err(host_error)?;
        if let Err(error) = names.directory(Lease::parent(&path)) {
            let _ = names.rename(&path, &staged);
            return Err(host_error(error));
        }
        names
            .rename(&path.join(ANCESTOR_PENDING), &path.join(ANCESTOR_PUBLISHED))
            .map_err(host_error)?;
        names.directory(&path).map_err(host_error)
    }
}

pub(super) fn resolve_partition(path: &Path) -> Result<Cow<'_, Path>, Refusal> {
    partition_directory_name(path)?;
    match path.symlink_metadata() {
        Ok(meta) if meta.is_symlink() => {
            let physical = path.canonicalize().map_err(host_error)?;
            partition_directory_name(&physical)?;
            Ok(Cow::Owned(physical))
        }
        Ok(_) => Ok(Cow::Borrowed(path)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Cow::Borrowed(path)),
        Err(error) => Err(host_error(error)),
    }
}

fn pending_from(path: &Path, names: &mut Names) -> Result<Vec<PathBuf>, Refusal> {
    let mut pending = BTreeSet::new();
    collect_ancestors(path, names, &mut BTreeSet::new(), &mut pending)?;
    let mut pending: Vec<_> = pending.into_iter().collect();
    pending.sort_by_key(|path| path.components().count());
    Ok(pending)
}

fn collect_ancestors(
    path: &Path,
    names: &mut Names,
    seen: &mut BTreeSet<PathBuf>,
    pending: &mut BTreeSet<PathBuf>,
) -> Result<(), Refusal> {
    for ancestor in path.ancestors() {
        if !seen.insert(ancestor.to_owned()) {
            continue;
        }
        match names.metadata(ancestor).map_err(host_error)? {
            // A missing component before '..' must be published before it can be traversed.
            None if ancestor.ends_with("..") => {}
            None => {
                partition_directory_name(ancestor)?;
                pending.insert(ancestor.to_owned());
            }
            Some(meta) if meta.is_symlink() || ancestor.ends_with("..") => {
                let physical = ancestor.canonicalize().map_err(host_error)?;
                if meta.is_symlink() {
                    let target =
                        Lease::parent(ancestor).join(fs::read_link(ancestor).map_err(host_error)?);
                    collect_ancestors(&target, names, seen, pending)?;
                }
                collect_ancestors(&physical, names, seen, pending)?;
            }
            Some(_)
                if names
                    .exists(&ancestor.join(ANCESTOR_PENDING))
                    .map_err(host_error)? =>
            {
                let physical = ancestor.canonicalize().map_err(host_error)?;
                partition_directory_name(&physical)?;
                pending.insert(physical);
            }
            Some(_) => {}
        }
    }
    Ok(())
}

pub(super) fn verify_directory(path: &Path) -> Result<(), Refusal> {
    if !path.symlink_metadata().map_err(host_error)?.is_dir() {
        return Err(damage(
            "publish the directory by its real name, without a symlink",
        ));
    }
    Ok(())
}

pub(super) fn claim_directory(path: &Path, names: &mut Names) -> Result<Lease, Refusal> {
    verify_directory(path)?;
    let fd = open(
        path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW,
        Mode::empty(),
    )
    .map_err(|error| host_error(error.into()))?;
    names.claim(File::from(fd), path)
}

pub(super) fn stage(path: &Path, suffix: &str) -> Result<PathBuf, Refusal> {
    let name = partition_directory_name(path)?;
    let bytes = name.as_encoded_bytes();
    if bytes.len() + suffix.len() <= 255 {
        let mut name = name.to_owned();
        name.push(suffix);
        return Ok(path.with_file_name(name));
    }
    let hash = name_hash(bytes.iter().copied());
    // A legal final name cannot generate three trailing .stage suffixes.
    Ok(path.with_file_name(format!(".exact-ancestor-{hash:032x}.stage.stage{suffix}")))
}

pub(super) fn recovery_destination(path: &Path, names: &mut Names) -> Result<PathBuf, Refusal> {
    let staged = staging(path)?;
    if !names.exists(&staged).map_err(host_error)? {
        return Ok(staged);
    }
    let recovery = stage(path, ".stage.stage")?;
    if names.exists(&recovery).map_err(host_error)? {
        return Err(damage(
            "both staging names are occupied; move one aside before retrying",
        ));
    }
    Ok(recovery)
}

pub(super) fn publication_stage(path: &Path, names: &mut Names) -> Result<PathBuf, Refusal> {
    let recovery = stage(path, ".stage.stage")?;
    if marked_stage(&recovery, names)? {
        Ok(recovery)
    } else {
        staging(path)
    }
}

fn marked_stage(path: &Path, names: &mut Names) -> Result<bool, Refusal> {
    if !names
        .metadata(path)
        .map_err(host_error)?
        .is_some_and(|meta| meta.is_dir())
    {
        return Ok(false);
    }
    match verified_marker(path, names) {
        Ok(marked) => Ok(marked),
        Err(Refusal::CannotRecover(_)) => Ok(false),
        Err(error) => Err(error),
    }
}

pub(super) fn staged_entries(
    mut entries: impl Iterator<Item = io::Result<fs::DirEntry>>,
    marked: bool,
) -> Result<(), Refusal> {
    let first = entries.next().transpose().map_err(host_error)?;
    let second = entries.next().transpose().map_err(host_error)?;
    if !marked && (first.is_some() || second.is_some()) {
        return Err(damage("the staged ancestor contains unexpected entries"));
    }
    Ok(())
}

pub(super) fn verified_marker(path: &Path, names: &mut Names) -> Result<bool, Refusal> {
    verified_file(&path.join(ANCESTOR_PENDING), names)
}

/// Whether `marker`, the pending marker or the published witness, holds the marker's bytes.
fn verified_file(marker: &Path, names: &mut Names) -> Result<bool, Refusal> {
    let collision = || {
        let name = marker.file_name().unwrap_or_default().to_string_lossy();
        damage(&format!(
            "the ancestor file {name} is foreign; keep it outside the publication directory"
        ))
    };
    match marker.symlink_metadata() {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Err(collision()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(host_error(error)),
    }
    names.read(marker).map_err(host_error)?;
    let fd = open(
        marker,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK,
        Mode::empty(),
    )
    .map_err(|error| host_error(error.into()))?;
    let file = File::from(fd);
    let meta = file.metadata().map_err(host_error)?;
    if !meta.is_file() || meta.len() != MARKER.len() as u64 {
        return Err(collision());
    }
    let mut bytes = [0; MARKER.len()];
    file.read_exact_at(&mut bytes, 0).map_err(host_error)?;
    if bytes.as_slice() != MARKER {
        return Err(collision());
    }
    Ok(true)
}

pub(super) fn mark_publication(path: &Path, names: &mut Names) -> Result<bool, Refusal> {
    let marked = verified_marker(path, names)?;
    let marker_path = path.join(ANCESTOR_PENDING);
    // A previous directory sync may have lost the marker's name, even if it is visible.
    // Install a new synced draft before moving this directory.
    let nonce = names::random_bits().map_err(host_error)?;
    let draft = Lease::parent(path).join(format!("{MARKER_DRAFT_PREFIX}{nonce:032x}.stage"));
    let made = names.made.len();
    let written = names.fresh(&draft).and_then(|marker| {
        names.put(&marker, 0, MARKER)?;
        names.barrier(&marker)?;
        names.rename(&draft, &marker_path)
    });
    if let Err(error) = written {
        if names.made.len() > made {
            let _ = names.unlink(&draft);
        }
        return Err(host_error(error));
    }
    names.directory(path).map_err(host_error)?;
    Ok(!marked)
}

pub(super) fn clear_publication(path: &Path, names: &mut Names) -> Result<(), Refusal> {
    names
        .unlink(&path.join(ANCESTOR_PENDING))
        .map_err(host_error)?;
    names.directory(path).map_err(host_error)
}
