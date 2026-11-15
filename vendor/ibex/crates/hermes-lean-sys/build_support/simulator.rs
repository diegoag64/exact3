pub(crate) fn apple_simulator_arch(target: &str) -> Option<&'static str> {
    match target {
        "aarch64-apple-ios-sim" | "aarch64-apple-tvos-sim" => Some("arm64"),
        // Rust's x86_64 iOS/tvOS triples are simulator-only and predate the
        // explicit `-sim` suffix used by the arm64 triples.
        "x86_64-apple-ios" | "x86_64-apple-tvos" => Some("x86_64"),
        _ => None,
    }
}

/// Prepare one isolated Apple Simulator native-link closure. Every source is
/// opened without following a final symlink, checked as a regular file, and
/// copied into private content-addressed staging while that same handle is
/// hashed. `lipo` only sees those snapshots. If any snapshot is fat, every
/// member must match the selected bundle receipt before it can be derived.
/// Receipt-free legacy overrides remain supported when every archive is
/// already thin and matches the requested architecture.
pub(crate) fn prepare_apple_simulator_link_archives(
    install: &EngineInstall,
    target: &str,
    out_dir: &Path,
    archives: &[LinkArchive],
) -> Result<Vec<PreparedLinkArchive>, String> {
    prepare_apple_simulator_link_archives_with_lipo(
        install,
        target,
        out_dir,
        archives,
        Path::new("lipo"),
    )
}

pub(crate) fn prepare_apple_simulator_link_archives_with_lipo(
    install: &EngineInstall,
    target: &str,
    out_dir: &Path,
    archives: &[LinkArchive],
    lipo: &Path,
) -> Result<Vec<PreparedLinkArchive>, String> {
    let Some(arch) = apple_simulator_arch(target) else {
        return Ok(archives
            .iter()
            .map(|archive| PreparedLinkArchive {
                library: archive.library.clone(),
                source: archive.source.clone(),
                linked: archive.source.clone(),
                source_digest: None,
                derivative_digest: None,
            })
            .collect());
    };

    fs::create_dir_all(out_dir).map_err(|error| {
        format!(
            "cannot create Apple Simulator staging parent {}: {error}",
            out_dir.display()
        )
    })?;
    let snapshot_temp = tempfile::Builder::new()
        .prefix(".hermes-lean-sys-snapshot-")
        .tempdir_in(out_dir)
        .map_err(|error| {
            format!(
                "cannot create private Apple Simulator staging under {}: {error}",
                out_dir.display()
            )
        })?;
    let mut snapshots = Vec::with_capacity(archives.len());
    let mut file_names = BTreeSet::new();
    let mut libraries = BTreeSet::new();
    for archive in archives {
        let file_name = archive
            .source
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                format!(
                    "Apple Simulator link archive {} has no UTF-8 file name",
                    archive.source.display()
                )
            })?
            .to_owned();
        if !file_names.insert(file_name.clone()) {
            return Err(format!(
                "Apple Simulator link closure contains duplicate archive file name {file_name}"
            ));
        }
        if !libraries.insert(archive.library.clone()) {
            return Err(format!(
                "Apple Simulator link closure contains duplicate library name {}",
                archive.library
            ));
        }
        let staged = snapshot_temp.path().join(&file_name);
        let actual = copy_regular_archive_while_hashing(&archive.source, &staged)?;
        let authenticated = if let Some(expected) =
            install.authenticated_archive_digests.get(&archive.source)
        {
            if &actual != expected {
                return Err(format!(
                    "cannot prepare Apple Simulator link archive {}: the selected bundle receipt records {}, but the archive snapshot has {}",
                    archive.source.display(),
                    expected,
                    actual
                ));
            }
            true
        } else {
            false
        };
        snapshots.push(SnapshotArchive {
            archive: archive.clone(),
            file_name,
            source_digest: actual,
            authenticated,
        });
    }
    // The verified snapshots stay in the private (0700) temporary directory and
    // are never published: lipo reads them there, and the directory is removed
    // when this function returns.
    let snapshot_dir = snapshot_temp.path();

    let mut inspected = Vec::with_capacity(snapshots.len());
    for snapshot in snapshots {
        let staged = snapshot_dir.join(&snapshot.file_name);
        let architectures = lipo_architectures(lipo, &staged)?;
        if architectures.len() == 1 {
            if architectures[0] != arch {
                return Err(format!(
                    "thin Apple Simulator archive {} is architecture {}, not required architecture {arch}",
                    snapshot.archive.source.display(),
                    architectures[0]
                ));
            }
        } else if !architectures.iter().any(|candidate| candidate == arch) {
            return Err(format!(
                "universal Apple Simulator archive {} contains architectures {}, not required architecture {arch}",
                snapshot.archive.source.display(),
                architectures.join(", ")
            ));
        }
        inspected.push(InspectedArchive {
            snapshot,
            architectures,
        });
    }

    if inspected.iter().any(|archive| archive.is_fat()) {
        let missing: Vec<_> = inspected
            .iter()
            .filter(|archive| !archive.snapshot.authenticated)
            .map(|archive| archive.snapshot.archive.source.display().to_string())
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "cannot derive a universal Apple Simulator link closure without a canonical receipt authenticating every member; missing {}",
                missing.join(", ")
            ));
        }
    }

    let link_temp = tempfile::Builder::new()
        .prefix(".hermes-lean-sys-link-")
        .tempdir_in(out_dir)
        .map_err(|error| {
            format!(
                "cannot create private Apple Simulator link closure under {}: {error}",
                out_dir.display()
            )
        })?;
    let mut outputs = Vec::with_capacity(inspected.len());
    let mut closure_identity = Sha256::new();
    identity_field(&mut closure_identity, b"hermes-lean-sys-link-closure-v1");
    identity_field(&mut closure_identity, arch.as_bytes());
    for inspected in &inspected {
        let staged = snapshot_dir.join(&inspected.snapshot.file_name);
        let destination = link_temp.path().join(&inspected.snapshot.file_name);
        let linked_digest = if inspected.is_fat() {
            // lipo writes into the private snapshot directory; the closure gets
            // a copy taken through one no-follow handle, hashed as it is copied.
            let thinned = snapshot_dir.join(format!("{}.thin", inspected.snapshot.file_name));
            let output = std::process::Command::new(lipo)
                .arg("-thin")
                .arg(arch)
                .arg(&staged)
                .arg("-output")
                .arg(&thinned)
                .output()
                .map_err(|error| lipo_launch_error(&staged, error))?;
            if !output.status.success() {
                return Err(format!(
                    "lipo -thin {arch} failed for verified snapshot of {} with {}: {}",
                    inspected.snapshot.archive.source.display(),
                    output.status,
                    String::from_utf8_lossy(&output.stderr).trim()
                ));
            }
            let digest = copy_regular_archive_while_hashing(&thinned, &destination)?;
            let derivative_architectures = lipo_architectures(lipo, &destination)?;
            if derivative_architectures != [arch] {
                return Err(format!(
                    "lipo produced {} with architectures {}, expected only {arch}",
                    destination.display(),
                    derivative_architectures.join(", ")
                ));
            }
            digest
        } else {
            copy_regular_archive_while_hashing(&staged, &destination)?
        };
        if !inspected.is_fat() && linked_digest != inspected.snapshot.source_digest {
            return Err(format!(
                "byte-preserving Apple Simulator closure copy {} has digest {}, expected {}",
                destination.display(),
                linked_digest,
                inspected.snapshot.source_digest
            ));
        }
        let derivative_digest = inspected.is_fat().then(|| linked_digest.clone());
        identity_field(
            &mut closure_identity,
            inspected.snapshot.archive.library.as_bytes(),
        );
        identity_field(
            &mut closure_identity,
            inspected.snapshot.file_name.as_bytes(),
        );
        identity_field(&mut closure_identity, linked_digest.as_bytes());
        outputs.push(derivative_digest);
    }
    let closure_dir = out_dir.join(format!(
        "hermes-lean-sys-link-{arch}-{:x}",
        closure_identity.finalize()
    ));
    seal_read_only(link_temp.path())?;
    publish_private_directory(link_temp, &closure_dir)?;
    // Only the published closure is linked. Earlier snapshots and closures
    // (a mutable local override can produce a new one on every rebuild) are
    // pruned so OUT_DIR holds one closure per architecture.
    prune_simulator_staging(out_dir, arch, &closure_dir)?;

    let prepared = inspected
        .into_iter()
        .zip(outputs)
        .map(|(inspected, derivative_digest)| PreparedLinkArchive {
            library: inspected.snapshot.archive.library,
            source: inspected.snapshot.archive.source,
            linked: closure_dir.join(inspected.snapshot.file_name),
            source_digest: Some(inspected.snapshot.source_digest),
            derivative_digest,
        })
        .collect();
    Ok(prepared)
}

struct SnapshotArchive {
    archive: LinkArchive,
    file_name: String,
    source_digest: String,
    authenticated: bool,
}

struct InspectedArchive {
    snapshot: SnapshotArchive,
    architectures: Vec<String>,
}

impl InspectedArchive {
    fn is_fat(&self) -> bool {
        self.architectures.len() > 1
    }
}

fn identity_field(identity: &mut Sha256, field: &[u8]) {
    identity.update((field.len() as u64).to_be_bytes());
    identity.update(field);
}

fn copy_regular_archive_while_hashing(source: &Path, destination: &Path) -> Result<String, String> {
    let path_metadata = fs::symlink_metadata(source)
        .map_err(|error| format!("cannot inspect link archive {}: {error}", source.display()))?;
    if path_metadata.file_type().is_symlink() {
        return Err(format!(
            "Apple Simulator link archive {} is a symlink; only regular files are accepted",
            source.display()
        ));
    }
    if !path_metadata.is_file() {
        return Err(format!(
            "Apple Simulator link archive {} is not a regular file",
            source.display()
        ));
    }

    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut input = options.open(source).map_err(|error| {
        format!(
            "cannot open regular Apple Simulator link archive {} without following symlinks: {error}",
            source.display()
        )
    })?;
    let opened_metadata = input.metadata().map_err(|error| {
        format!(
            "cannot inspect opened Apple Simulator link archive {}: {error}",
            source.display()
        )
    })?;
    if !opened_metadata.is_file() {
        return Err(format!(
            "Apple Simulator link archive {} changed to a non-regular file while opening",
            source.display()
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if path_metadata.dev() != opened_metadata.dev()
            || path_metadata.ino() != opened_metadata.ino()
        {
            return Err(format!(
                "Apple Simulator link archive {} changed while it was being opened",
                source.display()
            ));
        }
    }

    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
        .map_err(|error| {
            format!(
                "cannot create private Apple Simulator snapshot {}: {error}",
                destination.display()
            )
        })?;
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = input.read(&mut buffer).map_err(|error| {
            format!(
                "cannot read Apple Simulator link archive {}: {error}",
                source.display()
            )
        })?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
        output.write_all(&buffer[..count]).map_err(|error| {
            format!(
                "cannot write private Apple Simulator snapshot {}: {error}",
                destination.display()
            )
        })?;
    }
    output.flush().map_err(|error| {
        format!(
            "cannot flush private Apple Simulator snapshot {}: {error}",
            destination.display()
        )
    })?;
    Ok(format!("sha256-{:x}", digest.finalize()))
}

/// Make every file in a private staging directory read-only before it is
/// published. The directory itself is `tempfile`'s owner-only (0700) directory,
/// so other accounts cannot reach it; a process running as the same account can
/// already replace the toolchain, Cargo home and target directory, and is outside
/// this crate's threat model. Read-only files only stop accidental rewrites.
fn seal_read_only(directory: &Path) -> Result<(), String> {
    let entries = fs::read_dir(directory).map_err(|error| {
        format!(
            "cannot list Apple Simulator staging {}: {error}",
            directory.display()
        )
    })?;
    for entry in entries {
        let entry = entry.map_err(|error| {
            format!(
                "cannot list Apple Simulator staging {}: {error}",
                directory.display()
            )
        })?;
        let metadata = fs::symlink_metadata(entry.path()).map_err(|error| {
            format!(
                "cannot inspect staged archive {}: {error}",
                entry.path().display()
            )
        })?;
        if !metadata.is_file() {
            return Err(format!(
                "Apple Simulator staging {} contains a non-regular entry {}",
                directory.display(),
                entry.path().display()
            ));
        }
        let mut permissions = metadata.permissions();
        permissions.set_readonly(true);
        fs::set_permissions(entry.path(), permissions).map_err(|error| {
            format!(
                "cannot seal staged archive {}: {error}",
                entry.path().display()
            )
        })?;
    }
    Ok(())
}

/// Remove this crate's earlier snapshot and link-closure directories for
/// `arch`, keeping only `keep`. Snapshots are not needed once the closure is
/// published. Read-only files inside are removable because removal depends on
/// the (owner-writable) parent directory.
fn prune_simulator_staging(out_dir: &Path, arch: &str, keep: &Path) -> Result<(), String> {
    let snapshot_prefix = format!("hermes-lean-sys-snapshot-{arch}-");
    let link_prefix = format!("hermes-lean-sys-link-{arch}-");
    let entries = fs::read_dir(out_dir).map_err(|error| {
        format!(
            "cannot list Apple Simulator staging parent {}: {error}",
            out_dir.display()
        )
    })?;
    for entry in entries {
        let entry = entry.map_err(|error| {
            format!(
                "cannot list Apple Simulator staging parent {}: {error}",
                out_dir.display()
            )
        })?;
        let path = entry.path();
        if path == keep {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !(name.starts_with(&snapshot_prefix) || name.starts_with(&link_prefix)) {
            continue;
        }
        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| format!("cannot inspect {}: {error}", path.display()))?;
        let removed = if metadata.is_dir() {
            fs::remove_dir_all(&path)
        } else {
            fs::remove_file(&path)
        };
        removed.map_err(|error| {
            format!(
                "cannot prune stale Apple Simulator staging {}: {error}",
                path.display()
            )
        })?;
    }
    Ok(())
}

fn publish_private_directory(
    temporary: tempfile::TempDir,
    destination: &Path,
) -> Result<(), String> {
    match fs::symlink_metadata(destination) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
            fs::remove_dir_all(destination).map_err(|error| {
                format!(
                    "cannot clear stale private Apple Simulator directory {}: {error}",
                    destination.display()
                )
            })?;
        }
        Ok(_) => {
            fs::remove_file(destination).map_err(|error| {
                format!(
                    "cannot replace stale Apple Simulator path {}: {error}",
                    destination.display()
                )
            })?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "cannot inspect Apple Simulator directory {}: {error}",
                destination.display()
            ));
        }
    }
    let source = temporary.keep();
    if let Err(error) = fs::rename(&source, destination) {
        let _ = fs::remove_dir_all(&source);
        return Err(format!(
            "cannot publish private Apple Simulator directory {}: {error}",
            destination.display()
        ));
    }
    Ok(())
}

fn lipo_architectures(lipo: &Path, archive: &Path) -> Result<Vec<String>, String> {
    let output = std::process::Command::new(lipo)
        .arg("-archs")
        .arg(archive)
        .output()
        .map_err(|error| lipo_launch_error(archive, error))?;
    if !output.status.success() {
        return Err(format!(
            "lipo -archs failed for {} with {}: {}",
            archive.display(),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let architectures: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    if architectures.is_empty() {
        return Err(format!(
            "lipo -archs reported no architectures for {}",
            archive.display()
        ));
    }
    Ok(architectures)
}

fn lipo_launch_error(archive: &Path, error: io::Error) -> String {
    if error.kind() == io::ErrorKind::NotFound {
        format!(
            "cannot run `lipo` for Apple Simulator archive {}; install Xcode command-line tools (run `xcode-select --install`)",
            archive.display()
        )
    } else {
        format!(
            "cannot run `lipo` for Apple Simulator archive {}: {error}",
            archive.display()
        )
    }
}

struct DigestWriter<'a>(&'a mut Sha256);

impl Write for DigestWriter<'_> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.0.update(buffer);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
