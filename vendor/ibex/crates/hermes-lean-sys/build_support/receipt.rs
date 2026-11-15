fn authenticate_compiler(layout: &InstallLayout, compiler: &Path) -> Result<(), String> {
    let Some(receipt) = read_receipt_claims(layout)? else {
        return Ok(());
    };
    let receipt_path = layout.root.join("hermes-input-receipt.json");
    let expected = receipt.compiler_digest.ok_or_else(|| {
        format!(
            "{} has no compiler digest, so {} cannot be authenticated before execution",
            receipt_path.display(),
            compiler.display()
        )
    })?;
    let actual = digest_file(compiler)?;
    if expected != actual {
        return Err(format!(
            "{} records compiler digest {}, but selected hermesc {} has {}; refusing to execute an unauthenticated compiler",
            receipt_path.display(),
            expected,
            compiler.display(),
            actual
        ));
    }
    Ok(())
}

/// The lean VM archive is offered only when the install's receipt has
/// authenticated it. `validate_receipt` (already run for this layout) refuses a
/// receipt that doesn't bind a present lean archive, so a receipt plus a lean
/// archive means an authenticated one. A receipt-free legacy layout keeps
/// working for the full VM, but exports no lean identity and can't satisfy
/// `link-lean`: its lean archive would be a self-measured, unattested digest.
fn authenticated_lean_archive(layout: &InstallLayout) -> Option<PathBuf> {
    (layout.root.join("hermes-input-receipt.json").is_file() && layout.lean_vm_archive.is_file())
        .then(|| layout.lean_vm_archive.clone())
}

fn authenticated_archive_digests(
    layout: &InstallLayout,
) -> Result<BTreeMap<PathBuf, String>, String> {
    let Some(receipt) = read_receipt_claims(layout)? else {
        return Ok(BTreeMap::new());
    };
    let Some(archive_digests) = receipt.archive_digests else {
        return Ok(BTreeMap::new());
    };
    archive_digests
        .into_iter()
        .map(|(relative, digest)| {
            safe_relative_path(&layout.root, Path::new(&relative)).map(|path| (path, digest))
        })
        .collect()
}

fn validate_receipt(
    layout: &InstallLayout,
    compiler: &Path,
    validate_compiler_digest: bool,
    engine_digest: &str,
    bytecode_version: &str,
) -> Result<(), String> {
    let receipt_path = layout.root.join("hermes-input-receipt.json");
    let Some(receipt) = read_receipt_claims(layout)? else {
        if layout.target.ends_with("-unknown-linux-gnu") || layout.target == "aarch64-linux-android"
        {
            return Err(format!(
                "Hermes install {} has no canonical receipt binding its ICU code and base/English-Intl/full data archives",
                layout.root.display()
            ));
        }
        return Ok(());
    };
    if layout.icu_en_data_archive.is_some() {
        validate_bundled_icu_receipt(layout, &receipt, &receipt_path)?;
    }
    let receipt_archive = safe_relative_path(&layout.root, Path::new(&receipt.engine_binary))?;
    let selected_archive = fs::canonicalize(&layout.vm_archive).map_err(|error| {
        format!(
            "cannot resolve selected Hermes archive {}: {error}",
            layout.vm_archive.display()
        )
    })?;
    let described_archive = fs::canonicalize(&receipt_archive).map_err(|error| {
        format!(
            "receipt engine archive {} does not exist: {error}",
            receipt_archive.display()
        )
    })?;
    if selected_archive != described_archive {
        return Err(format!(
            "{} describes engine archive {}, but hermes-lean-sys selected {}",
            receipt_path.display(),
            receipt.engine_binary,
            layout.vm_archive.display()
        ));
    }
    if receipt.engine_digest != engine_digest {
        return Err(format!(
            "{} records engine digest {}, but ENGINE_DIGEST is {}",
            receipt_path.display(),
            receipt.engine_digest,
            engine_digest
        ));
    }
    // A receipt governs every VM archive present in its install, independent
    // of which link feature this compilation enables. This prevents a
    // build-dependency instance from exporting an unauthenticated lean
    // identity for a sibling runtime instance to trust.
    if layout.lean_vm_archive.is_file() {
        let lean_digest = digest_file(&layout.lean_vm_archive)?;
        let relative = layout
            .lean_vm_archive
            .strip_prefix(&layout.root)
            .map_err(|_| {
                format!(
                    "selected lean Hermes archive {} is outside engine root {}",
                    layout.lean_vm_archive.display(),
                    layout.root.display()
                )
            })?
            .to_string_lossy()
            .replace('\\', "/");
        let manifest = receipt.archive_digests.as_ref().ok_or_else(|| {
            format!(
                "{} has no archive manifest, so it cannot authenticate selected lean Hermes archive {}",
                receipt_path.display(),
                layout.lean_vm_archive.display()
            )
        })?;
        let recorded = manifest.get(&relative).ok_or_else(|| {
            format!(
                "{} does not bind selected lean Hermes archive {} in its archive manifest",
                receipt_path.display(),
                relative
            )
        })?;
        if recorded != &lean_digest {
            return Err(format!(
                "{} records lean engine digest {}, but LEAN_ENGINE_DIGEST is {}",
                receipt_path.display(),
                recorded,
                lean_digest
            ));
        }
    }
    if validate_compiler_digest {
        if let Some(compiler_digest) = receipt.compiler_digest {
            let selected_compiler_digest = digest_file(compiler)?;
            if compiler_digest != selected_compiler_digest {
                return Err(format!(
                    "{} records compiler digest {}, but selected hermesc {} has {}; the receipt describes a different compiler than this build uses",
                    receipt_path.display(),
                    compiler_digest,
                    compiler.display(),
                    selected_compiler_digest
                ));
            }
        }
    }
    if let Some(receipt_version) = receipt.bytecode_version {
        if receipt_version != bytecode_version {
            return Err(format!(
                "{} records HBC bytecode version {}, but selected hermesc {} reports {}",
                receipt_path.display(),
                receipt_version,
                compiler.display(),
                bytecode_version
            ));
        }
    }
    Ok(())
}

fn validate_bundled_icu_receipt(
    layout: &InstallLayout,
    receipt: &ReceiptClaims,
    receipt_path: &Path,
) -> Result<(), String> {
    let icu = receipt
        .icu
        .as_ref()
        .ok_or_else(|| format!("{} has no pinned ICU metadata", receipt_path.display()))?;
    let manifest = receipt.archive_digests.as_ref().ok_or_else(|| {
        format!(
            "{} has no archive manifest for bundled ICU",
            receipt_path.display()
        )
    })?;
    let required = [
        (
            "ICU i18n code archive",
            layout.icu_i18n_archive.as_ref(),
            icu.code_archives.first(),
        ),
        (
            "ICU Unicode code archive",
            layout.icu_uc_archive.as_ref(),
            icu.code_archives.get(1),
        ),
        (
            "base ICU data archive",
            layout.icu_data_archive.as_ref(),
            Some(&icu.trimmed_data_archive),
        ),
        (
            "English-Intl ICU data archive",
            layout.icu_en_data_archive.as_ref(),
            Some(&icu.en_data_archive),
        ),
        (
            "full ICU data archive",
            layout.icu_full_data_archive.as_ref(),
            Some(&icu.full_data_archive),
        ),
    ];
    for (label, selected, claimed) in required {
        let selected = selected.ok_or_else(|| format!("bundled ICU layout has no {label}"))?;
        let claimed =
            claimed.ok_or_else(|| format!("{} has no {label}", receipt_path.display()))?;
        let relative = relative_install_path(&layout.root, selected)?;
        if &relative != claimed {
            return Err(format!(
                "{} records {label} {}, but hermes-lean-sys selected {}",
                receipt_path.display(),
                claimed,
                relative
            ));
        }
        let recorded = manifest.get(&relative).ok_or_else(|| {
            format!(
                "{} does not bind selected {label} {}",
                receipt_path.display(),
                relative
            )
        })?;
        let actual = digest_file(selected)?;
        if recorded != &actual {
            return Err(format!(
                "{} records {label} digest {}, but selected archive has {}",
                receipt_path.display(),
                recorded,
                actual
            ));
        }
    }

    for (label, selected, claimed_path, claimed_digest) in [
        (
            "base ICU data filter",
            layout.icu_trimmed_filter.as_ref(),
            &icu.trimmed_filter_path,
            &icu.trimmed_filter_digest,
        ),
        (
            "English-Intl ICU data filter",
            layout.icu_en_filter.as_ref(),
            &icu.en_filter_path,
            &icu.en_filter_digest,
        ),
    ] {
        let selected = selected.ok_or_else(|| format!("bundled ICU layout has no {label}"))?;
        let relative = relative_install_path(&layout.root, selected)?;
        if &relative != claimed_path {
            return Err(format!(
                "{} records {label} {}, but hermes-lean-sys selected {}",
                receipt_path.display(),
                claimed_path,
                relative
            ));
        }
        let actual = digest_file(selected)?;
        if &actual != claimed_digest {
            return Err(format!(
                "{} records {label} digest {}, but selected filter has {}",
                receipt_path.display(),
                claimed_digest,
                actual
            ));
        }
    }
    Ok(())
}

fn relative_install_path(root: &Path, path: &Path) -> Result<String, String> {
    path.strip_prefix(root)
        .map(|relative| relative.to_string_lossy().replace('\\', "/"))
        .map_err(|_| {
            format!(
                "selected Hermes input {} is outside install root {}",
                path.display(),
                root.display()
            )
        })
}

fn read_receipt_claims(layout: &InstallLayout) -> Result<Option<ReceiptClaims>, String> {
    let receipt_path = layout.root.join("hermes-input-receipt.json");
    if !receipt_path.is_file() {
        if layout.requires_receipt {
            return Err(format!(
                "pinned Hermes bundle is missing {}",
                receipt_path.display()
            ));
        }
        return Ok(None);
    }
    let bytes = read_regular_file(&receipt_path)?;
    let document: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|error| format!("cannot parse {}: {error}", receipt_path.display()))?;
    if document.get("schema").and_then(serde_json::Value::as_str) == Some(receipt_schema::SCHEMA) {
        let receipt_target = receipt_schema::bundle_target_for_rust_target(&layout.target);
        let receipt =
            receipt_schema::validate(&document, Some(receipt_target)).map_err(|error| {
                format!(
                    "invalid canonical receipt {}: {error}",
                    receipt_path.display()
                )
            })?;
        debug_assert_eq!(receipt.target, receipt_target);
        let archive_digests = document["archives"]
            .as_array()
            .expect("canonical validator requires archives")
            .iter()
            .map(|entry| {
                let path = entry["path"]
                    .as_str()
                    .expect("canonical validator requires archive paths")
                    .to_owned();
                let digest = receipt
                    .archive_digests()
                    .get(&path)
                    .expect("canonical validator parsed every archive")
                    .to_owned();
                (path, digest)
            })
            .collect();
        return Ok(Some(ReceiptClaims {
            engine_binary: receipt.engine_binary,
            engine_digest: receipt.engine_digest,
            compiler_digest: Some(receipt.compiler_digest),
            bytecode_version: Some(receipt.bytecode_version.to_string()),
            archive_digests: Some(archive_digests),
            icu: receipt.icu,
        }));
    }
    if layout.requires_receipt {
        return Err(format!(
            "pinned Hermes bundle receipt {} is not schema {}",
            receipt_path.display(),
            receipt_schema::SCHEMA
        ));
    }

    let receipt: Receipt = serde_json::from_value(document)
        .map_err(|error| format!("cannot parse legacy {}: {error}", receipt_path.display()))?;
    let bytecode_version = match receipt.bytecode.map(|bytecode| bytecode.version) {
        None => None,
        Some(serde_json::Value::Number(number)) => Some(number.to_string()),
        Some(serde_json::Value::String(text)) => Some(text),
        Some(other) => {
            return Err(format!(
                "{} has invalid bytecode.version {other}",
                receipt_path.display()
            ));
        }
    };
    Ok(Some(ReceiptClaims {
        engine_binary: receipt.engine.binary,
        engine_digest: receipt.engine.binary_digest,
        compiler_digest: receipt.compiler.and_then(|compiler| compiler.digest),
        bytecode_version,
        archive_digests: None,
        icu: None,
    }))
}

fn safe_relative_path(root: &Path, relative: &Path) -> Result<PathBuf, String> {
    if relative.as_os_str().is_empty() || relative.is_absolute() {
        return Err(format!(
            "unsafe absolute or empty path in Hermes receipt: {}",
            relative.display()
        ));
    }
    for component in relative.components() {
        if !matches!(component, Component::Normal(_)) {
            return Err(format!(
                "unsafe path in Hermes receipt: {}",
                relative.display()
            ));
        }
    }
    Ok(root.join(relative))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ArchiveEntryKind {
    Directory,
    File,
}

#[derive(Default)]
struct ArchivePathValidator {
    entries: BTreeMap<String, ArchiveEntryKind>,
    folded_namespace: BTreeMap<String, String>,
}

impl ArchivePathValidator {
    fn admit(&mut self, raw: &[u8], kind: ArchiveEntryKind) -> Result<PathBuf, String> {
        let normalized = normalize_archive_path(raw, kind)?;
        if self.entries.contains_key(&normalized) {
            return Err(format!("duplicate normalized tar path {normalized:?}"));
        }

        let components: Vec<&str> = normalized.split('/').collect();
        for index in 1..=components.len() {
            let prefix = components[..index].join("/");
            let folded = prefix.to_lowercase();
            if let Some(existing) = self.folded_namespace.get(&folded) {
                if existing != &prefix {
                    return Err(format!(
                        "case-folded tar path collision between {existing:?} and {prefix:?}"
                    ));
                }
            } else {
                self.folded_namespace.insert(folded, prefix);
            }
        }

        for index in 1..components.len() {
            let ancestor = components[..index].join("/").to_lowercase();
            if self.entries.iter().any(|(path, entry_kind)| {
                path.to_lowercase() == ancestor && *entry_kind == ArchiveEntryKind::File
            }) {
                return Err(format!(
                    "tar path {normalized:?} has a file ancestor {}",
                    components[..index].join("/")
                ));
            }
        }
        if kind == ArchiveEntryKind::File {
            let descendant_prefix = format!("{}/", normalized.to_lowercase());
            if let Some(descendant) = self
                .entries
                .keys()
                .find(|path| path.to_lowercase().starts_with(&descendant_prefix))
            {
                return Err(format!(
                    "tar file path {normalized:?} conflicts with descendant {descendant:?}"
                ));
            }
        }

        self.entries.insert(normalized.clone(), kind);
        Ok(PathBuf::from(normalized))
    }
}

fn normalize_archive_path(raw: &[u8], kind: ArchiveEntryKind) -> Result<String, String> {
    let original = std::str::from_utf8(raw).map_err(|_| "tar path is not UTF-8".to_string())?;
    let path = if kind == ArchiveEntryKind::Directory {
        original.strip_suffix('/').unwrap_or(original)
    } else {
        original
    };
    if path.is_empty() || path.starts_with('/') || path.contains('\\') {
        return Err(format!(
            "unsafe absolute, empty, or backslash tar path {path:?}"
        ));
    }
    let mut normalized = Vec::new();
    for component in path.split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return Err(format!("unsafe tar path component in {path:?}"));
        }
        if component.ends_with('.') || component.ends_with(' ') {
            return Err(format!(
                "Windows-aliased trailing dot or space in tar path {path:?}"
            ));
        }
        if component
            .bytes()
            .any(|byte| matches!(byte, b'<' | b'>' | b':' | b'"' | b'|' | b'?' | b'*' | 0))
        {
            return Err(format!(
                "Windows prefix or forbidden character in tar path {path:?}"
            ));
        }
        let stem = component
            .split_once('.')
            .map_or(component, |(stem, _)| stem)
            .to_ascii_uppercase();
        let reserved = matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$" | "CONIN$" | "CONOUT$"
        ) || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|number| number.len() == 1 && matches!(number.as_bytes()[0], b'1'..=b'9'));
        if reserved {
            return Err(format!("Windows reserved name in tar path {path:?}"));
        }
        normalized.push(component);
    }
    Ok(normalized.join("/"))
}

fn open_regular_file(path: &Path) -> Result<File, String> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| format!("cannot inspect {}: {error}", path.display()))?;
    if !metadata.is_file() {
        return Err(format!("{} is not a regular file", path.display()));
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // A replacement between inspection and open must not block on a FIFO.
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options
        .open(path)
        .map_err(|error| format!("cannot open {}: {error}", path.display()))?;
    if !file
        .metadata()
        .map_err(|error| format!("cannot inspect opened {}: {error}", path.display()))?
        .is_file()
    {
        return Err(format!("{} is not a regular file", path.display()));
    }
    Ok(file)
}

fn read_regular_file(path: &Path) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    open_regular_file(path)?
        .read_to_end(&mut bytes)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    Ok(bytes)
}
