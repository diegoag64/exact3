/// Acquire a pinned bundle and publish it only after both archive/tree checks
/// and the caller's complete receipt/compiler/pairing validator succeed.
pub(crate) fn acquire_bundle<F>(
    pin: &BundlePin,
    options: &DownloadOptions,
    validate_bundle: F,
) -> Result<PathBuf, String>
where
    F: Fn(&Path) -> Result<(), String>,
{
    let expected_digest = parse_pin_sha256(pin.sha256)?;
    let recovery = format!(
        "this build pins {RELEASE_TAG}/{} at sha256-{expected_digest}; while online run `{} --target {}`",
        pin.asset,
        installer_command(options),
        pin.target,
    );
    let entry = options.cache_root.join(RELEASE_TAG).join(&expected_digest);
    if fs::symlink_metadata(&entry).is_ok() {
        match validate_cache_entry(&entry, &expected_digest).and_then(|()| validate_bundle(&entry))
        {
            Ok(()) => return Ok(entry),
            Err(error) if options.offline => {
                return Err(format!(
                    "cached Hermes bundle {} is invalid and offline mode is enabled: {error}; {recovery} to replace it, or set HERMES_LEAN_SYS_DIR to a complete local install",
                    entry.display(),
                ));
            }
            Err(_) => remove_cache_entry(&entry)?,
        }
    }
    if options.offline {
        return Err(format!(
            "Hermes bundle {} is not cached at {} and offline mode is enabled; {recovery} to install it, or set HERMES_LEAN_SYS_DIR to a complete local install",
            pin.asset,
            entry.display(),
        ));
    }

    let tag_dir = options.cache_root.join(RELEASE_TAG);
    fs::create_dir_all(&tag_dir)
        .map_err(|error| format!("cannot create Hermes cache {}: {error}", tag_dir.display()))?;
    let staging = tempfile::Builder::new()
        .prefix(".download-")
        .tempdir_in(&tag_dir)
        .map_err(|error| format!("cannot create a Hermes cache staging directory: {error}"))?;
    let archive_path = staging.path().join(CACHE_ARCHIVE);
    let url = format!(
        "{}/{}/{}",
        options.release_base_url.trim_end_matches('/'),
        RELEASE_TAG,
        pin.asset
    );
    download_archive(&url, &archive_path, &expected_digest)?;

    let extracted = staging.path().join("install");
    fs::create_dir(&extracted)
        .map_err(|error| format!("cannot create {}: {error}", extracted.display()))?;
    extract_archive_safely(&archive_path, &extracted)?;
    fs::rename(&archive_path, extracted.join(CACHE_ARCHIVE)).map_err(|error| {
        format!(
            "cannot retain the verified Hermes archive in {}: {error}",
            extracted.display()
        )
    })?;
    validate_cache_entry(&extracted, &expected_digest)?;
    validate_bundle(&extracted)?;

    match fs::rename(&extracted, &entry) {
        Ok(()) => Ok(entry),
        Err(error) if fs::symlink_metadata(&entry).is_ok() => {
            match validate_cache_entry(&entry, &expected_digest)
                .and_then(|()| validate_bundle(&entry))
            {
                Ok(()) => Ok(entry),
                Err(cache_error) => {
                    remove_cache_entry(&entry)?;
                    fs::rename(&extracted, &entry).map_err(|retry_error| {
                        format!(
                            "parallel Hermes cache install lost a race ({error}); the winning entry was invalid ({cache_error}) and replacing it failed: {retry_error}"
                        )
                    })?;
                    validate_cache_entry(&entry, &expected_digest)?;
                    validate_bundle(&entry)?;
                    Ok(entry)
                }
            }
        }
        Err(error) => Err(format!(
            "cannot atomically install Hermes bundle into {}: {error}",
            entry.display()
        )),
    }
}

fn remove_cache_entry(entry: &Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(entry).map_err(|error| {
        format!(
            "cannot inspect invalid cache entry {}: {error}",
            entry.display()
        )
    })?;
    if metadata.file_type().is_symlink() || !metadata.file_type().is_dir() {
        fs::remove_file(entry).map_err(|error| {
            format!(
                "cannot remove invalid cache entry {}: {error}",
                entry.display()
            )
        })
    } else {
        fs::remove_dir_all(entry).map_err(|error| {
            format!(
                "cannot remove invalid cache entry {}: {error}",
                entry.display()
            )
        })
    }
}

#[derive(Debug, Eq, PartialEq)]
struct ArchiveTree {
    files: BTreeMap<PathBuf, String>,
    directories: BTreeSet<PathBuf>,
}

fn validate_cache_entry(entry: &Path, expected_digest: &str) -> Result<(), String> {
    let metadata = fs::symlink_metadata(entry)
        .map_err(|error| format!("cannot inspect cache entry {}: {error}", entry.display()))?;
    if metadata.file_type().is_symlink() {
        return Err(format!("cache entry {} is a symlink", entry.display()));
    }
    if !metadata.file_type().is_dir() {
        return Err(format!(
            "cache entry {} is not a directory",
            entry.display()
        ));
    }

    let archive_path = entry.join(CACHE_ARCHIVE);
    let archive_metadata = fs::symlink_metadata(&archive_path).map_err(|error| {
        format!(
            "cached archive {} is missing or unreadable: {error}",
            archive_path.display()
        )
    })?;
    if !archive_metadata.file_type().is_file() {
        return Err(format!(
            "cached archive {} is not a regular file",
            archive_path.display()
        ));
    }
    let expected = archive_tree(&archive_path, expected_digest)?;
    let actual = extracted_tree(entry)?;
    if expected == actual {
        return Ok(());
    }
    for (path, digest) in &expected.files {
        match actual.files.get(path) {
            None => {
                return Err(format!(
                    "cached extraction is missing file {}",
                    path.display()
                ))
            }
            Some(actual_digest) if actual_digest != digest => {
                return Err(format!(
                    "cached extraction file {} has {}, not archive digest {}",
                    path.display(),
                    actual_digest,
                    digest
                ));
            }
            Some(_) => {}
        }
    }
    if let Some(path) = actual
        .files
        .keys()
        .find(|path| !expected.files.contains_key(*path))
    {
        return Err(format!(
            "cached extraction contains extra file {}",
            path.display()
        ));
    }
    if let Some(path) = expected
        .directories
        .iter()
        .find(|path| !actual.directories.contains(*path))
    {
        return Err(format!(
            "cached extraction is missing directory {}",
            path.display()
        ));
    }
    if let Some(path) = actual
        .directories
        .iter()
        .find(|path| !expected.directories.contains(*path))
    {
        return Err(format!(
            "cached extraction contains extra directory {}",
            path.display()
        ));
    }
    Err("cached extraction does not match its retained archive".to_string())
}

fn archive_tree(archive_path: &Path, expected_digest: &str) -> Result<ArchiveTree, String> {
    let mut file = File::open(archive_path)
        .map_err(|error| format!("cannot open {}: {error}", archive_path.display()))?;
    let mut digest = Sha256::new();
    io::copy(&mut file, &mut DigestWriter(&mut digest))
        .map_err(|error| format!("cannot hash {}: {error}", archive_path.display()))?;
    let actual_digest = format!("{:x}", digest.finalize());
    if actual_digest != expected_digest {
        return Err(format!(
            "cached archive {} has sha256-{}, not pinned sha256-{}",
            archive_path.display(),
            actual_digest,
            expected_digest
        ));
    }
    file.rewind()
        .map_err(|error| format!("cannot rewind {}: {error}", archive_path.display()))?;
    let decoder = GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    let mut tree = ArchiveTree {
        files: BTreeMap::new(),
        directories: BTreeSet::new(),
    };
    let mut paths = ArchivePathValidator::default();
    {
        let entries = archive
            .entries()
            .map_err(|error| format!("cannot read {}: {error}", archive_path.display()))?;
        for entry in entries {
            let mut entry = entry.map_err(|error| {
                format!(
                    "cannot read an entry from {}: {error}",
                    archive_path.display()
                )
            })?;
            let entry_type = entry.header().entry_type();
            let kind = if entry_type.is_dir() {
                ArchiveEntryKind::Directory
            } else if entry_type.is_file() {
                ArchiveEntryKind::File
            } else {
                return Err(format!(
                    "refusing non-file tar entry {:?}; links and special files are forbidden",
                    entry_type
                ));
            };
            let path = paths
                .admit(entry.path_bytes().as_ref(), kind)
                .map_err(|error| {
                    format!(
                        "refusing unsafe entry in {}: {error}",
                        archive_path.display()
                    )
                })?;
            if path == Path::new(CACHE_ARCHIVE) {
                return Err(format!(
                    "archive entry {} collides with cache metadata",
                    path.display()
                ));
            }
            add_parent_directories(&mut tree.directories, &path);
            if entry_type.is_dir() {
                tree.directories.insert(path);
            } else if entry_type.is_file() {
                let executable = entry.header().mode().unwrap_or(0o644) & 0o111 != 0;
                let mut digest = Sha256::new();
                io::copy(&mut entry, &mut DigestWriter(&mut digest)).map_err(|error| {
                    format!(
                        "cannot hash archive member {} from {}: {error}",
                        path.display(),
                        archive_path.display()
                    )
                })?;
                tree.files.insert(
                    path,
                    with_mode(format!("sha256-{:x}", digest.finalize()), executable),
                );
            }
        }
    }
    Ok(tree)
}

/// A cached file's identity is its digest plus, where the host has one, its
/// executable bit: extraction applies the archive's mode, so a cache entry whose
/// `bin/hermesc` lost its execute bit is stale and is refetched rather than
/// admitted and then failing with "permission denied" forever.
fn with_mode(digest: String, executable: bool) -> String {
    if cfg!(unix) && executable {
        format!("{digest} (executable)")
    } else {
        digest
    }
}

#[cfg(unix)]
fn is_executable(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_metadata: &fs::Metadata) -> bool {
    false
}

fn add_parent_directories(directories: &mut BTreeSet<PathBuf>, path: &Path) {
    let mut parent = path.parent();
    while let Some(directory) = parent {
        if directory.as_os_str().is_empty() {
            break;
        }
        directories.insert(directory.to_path_buf());
        parent = directory.parent();
    }
}

fn extracted_tree(root: &Path) -> Result<ArchiveTree, String> {
    fn visit(root: &Path, directory: &Path, tree: &mut ArchiveTree) -> Result<(), String> {
        let entries = fs::read_dir(directory).map_err(|error| {
            format!(
                "cannot read cache directory {}: {error}",
                directory.display()
            )
        })?;
        for entry in entries {
            let entry = entry.map_err(|error| {
                format!(
                    "cannot read an entry under {}: {error}",
                    directory.display()
                )
            })?;
            let path = entry.path();
            let relative = path.strip_prefix(root).map_err(|error| {
                format!("cannot make {} cache-relative: {error}", path.display())
            })?;
            let metadata = fs::symlink_metadata(&path)
                .map_err(|error| format!("cannot inspect {}: {error}", path.display()))?;
            if relative == Path::new(CACHE_ARCHIVE) {
                if !metadata.file_type().is_file() {
                    return Err(format!(
                        "cached archive {} is not a regular file",
                        path.display()
                    ));
                }
                continue;
            }
            if metadata.file_type().is_symlink() {
                return Err(format!(
                    "cached extraction contains symlink {}",
                    path.display()
                ));
            }
            if metadata.file_type().is_dir() {
                tree.directories.insert(relative.to_path_buf());
                visit(root, &path, tree)?;
            } else if metadata.file_type().is_file() {
                tree.files.insert(
                    relative.to_path_buf(),
                    with_mode(digest_file(&path)?, is_executable(&metadata)),
                );
            } else {
                return Err(format!(
                    "cached extraction contains special file {}",
                    path.display()
                ));
            }
        }
        Ok(())
    }

    let mut tree = ArchiveTree {
        files: BTreeMap::new(),
        directories: BTreeSet::new(),
    };
    visit(root, root, &mut tree)?;
    Ok(tree)
}

fn download_archive(url: &str, destination: &Path, expected_digest: &str) -> Result<(), String> {
    let response = ureq::get(url)
        .call()
        .map_err(|error| format!("cannot download pinned Hermes bundle {url}: {error}"))?;
    let mut reader = response.into_body().into_reader();
    let mut output = File::create(destination)
        .map_err(|error| format!("cannot create {}: {error}", destination.display()))?;
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = reader
            .read(&mut buffer)
            .map_err(|error| format!("cannot read pinned Hermes bundle {url}: {error}"))?;
        if count == 0 {
            break;
        }
        output
            .write_all(&buffer[..count])
            .map_err(|error| format!("cannot write {}: {error}", destination.display()))?;
        digest.update(&buffer[..count]);
    }
    output
        .sync_all()
        .map_err(|error| format!("cannot finish {}: {error}", destination.display()))?;
    let actual = format!("{:x}", digest.finalize());
    if actual != expected_digest {
        return Err(format!(
            "refusing Hermes bundle from {url}: SHA-256 mismatch (pinned {expected_digest}, downloaded {actual}); nothing was extracted"
        ));
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn verify_and_extract_archive(
    archive_path: &Path,
    expected_digest: &str,
    destination: &Path,
) -> Result<(), String> {
    let expected_digest = parse_pin_sha256(expected_digest)?;
    let actual = digest_file(archive_path)?
        .strip_prefix("sha256-")
        .expect("digest_file prefixes SHA-256")
        .to_owned();
    if actual != expected_digest {
        return Err(format!(
            "refusing Hermes bundle {}: SHA-256 mismatch (pinned {}, downloaded {}); nothing was extracted",
            archive_path.display(),
            expected_digest,
            actual
        ));
    }
    extract_archive_safely(archive_path, destination)
}

fn extract_archive_safely(archive_path: &Path, destination: &Path) -> Result<(), String> {
    validate_archive_entries(archive_path)?;
    match fs::symlink_metadata(destination) {
        Ok(metadata) if metadata.file_type().is_dir() => {}
        Ok(_) => {
            return Err(format!(
                "archive destination {} is not a directory",
                destination.display()
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => fs::create_dir(destination)
            .map_err(|error| format!("cannot create {}: {error}", destination.display()))?,
        Err(error) => {
            return Err(format!(
                "cannot inspect archive destination {}: {error}",
                destination.display()
            ));
        }
    }
    let file = File::open(archive_path)
        .map_err(|error| format!("cannot open {}: {error}", archive_path.display()))?;
    let decoder = GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    let entries = archive
        .entries()
        .map_err(|error| format!("cannot read {}: {error}", archive_path.display()))?;
    let mut paths = ArchivePathValidator::default();
    let mut created_directories = BTreeSet::new();
    for entry in entries {
        let mut entry = entry.map_err(|error| {
            format!(
                "cannot read an entry from {}: {error}",
                archive_path.display()
            )
        })?;
        let entry_type = entry.header().entry_type();
        let kind = if entry_type.is_dir() {
            ArchiveEntryKind::Directory
        } else if entry_type.is_file() {
            ArchiveEntryKind::File
        } else {
            unreachable!("archive entry types were validated before extraction");
        };
        let path = paths
            .admit(entry.path_bytes().as_ref(), kind)
            .expect("archive paths were validated before extraction");
        let output_path = destination.join(&path);
        if entry_type.is_dir() {
            create_extracted_directories(destination, &path, &mut created_directories)?;
        } else if entry_type.is_file() {
            if let Some(parent) = path.parent() {
                create_extracted_directories(destination, parent, &mut created_directories)?;
            }
            let mode = entry.header().mode().unwrap_or(0o644) & 0o777;
            let mut output = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&output_path)
                .map_err(|error| {
                    format!(
                        "refusing to overwrite extracted path {}: {error}",
                        output_path.display()
                    )
                })?;
            if let Err(error) = io::copy(&mut entry, &mut output) {
                drop(output);
                let _ = fs::remove_file(&output_path);
                return Err(format!(
                    "cannot extract regular file {}: {error}",
                    output_path.display()
                ));
            }
            set_extracted_permissions(&output_path, mode)?;
        } else {
            unreachable!("archive entry types were validated before extraction");
        }
    }
    Ok(())
}

fn create_extracted_directories(
    destination: &Path,
    relative: &Path,
    created: &mut BTreeSet<PathBuf>,
) -> Result<(), String> {
    let mut current_relative = PathBuf::new();
    for component in relative.components() {
        let Component::Normal(component) = component else {
            unreachable!("normalized archive path has only normal components");
        };
        current_relative.push(component);
        if created.contains(&current_relative) {
            continue;
        }
        let path = destination.join(&current_relative);
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                fs::create_dir(&path).map_err(|error| {
                    format!(
                        "cannot create extracted directory {}: {error}",
                        path.display()
                    )
                })?;
                created.insert(current_relative.clone());
            }
            Ok(_) => {
                return Err(format!(
                    "refusing to overwrite extracted path {}",
                    path.display()
                ));
            }
            Err(error) => {
                return Err(format!(
                    "cannot inspect extracted path {}: {error}",
                    path.display()
                ));
            }
        }
    }
    Ok(())
}

#[cfg(unix)]
fn set_extracted_permissions(path: &Path, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .map_err(|error| format!("cannot set permissions on {}: {error}", path.display()))
}

#[cfg(not(unix))]
fn set_extracted_permissions(_path: &Path, _mode: u32) -> Result<(), String> {
    Ok(())
}

fn validate_archive_entries(archive_path: &Path) -> Result<(), String> {
    let file = File::open(archive_path)
        .map_err(|error| format!("cannot open {}: {error}", archive_path.display()))?;
    let decoder = GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    let entries = archive
        .entries()
        .map_err(|error| format!("cannot read {}: {error}", archive_path.display()))?;
    let mut paths = ArchivePathValidator::default();
    for entry in entries {
        let entry = entry.map_err(|error| {
            format!(
                "cannot read an entry from {}: {error}",
                archive_path.display()
            )
        })?;
        let entry_type = entry.header().entry_type();
        let kind = if entry_type.is_dir() {
            ArchiveEntryKind::Directory
        } else if entry_type.is_file() {
            ArchiveEntryKind::File
        } else {
            return Err(format!(
                "refusing non-file tar entry type {:?}; links and special files are forbidden",
                entry_type
            ));
        };
        paths
            .admit(entry.path_bytes().as_ref(), kind)
            .map_err(|error| {
                format!(
                    "refusing unsafe entry in {}: {error}",
                    archive_path.display()
                )
            })?;
    }
    Ok(())
}

include!("tests.rs");
