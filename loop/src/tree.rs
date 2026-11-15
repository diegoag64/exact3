//! The tracked and unignored files of a working tree, read for revision checks.
use crate::process::capture;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::Instant;

pub(crate) struct Input {
    pub(crate) bytes: Vec<u8>,
    pub(crate) executable: bool,
    pub(crate) fingerprint: String,
    pub(crate) link: Option<(PathBuf, String)>,
}

pub(crate) type Inputs = BTreeMap<String, Input>;

pub(crate) fn inventory(root: &Path, deadline: Option<Instant>) -> Result<Inputs, String> {
    let files = capture(
        root,
        &["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
        &[],
        deadline,
    )?;
    let mut inputs = BTreeMap::new();
    for name in files.split('\0').filter(|s| !s.is_empty()) {
        if name == "target" || name.starts_with("target/") {
            continue;
        }
        let path = root.join(name);
        let metadata = match fs::symlink_metadata(&path) {
            Ok(value) => value,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("{name}: {error}")),
        };
        if !metadata.is_file() && !metadata.is_symlink() {
            return Err(format!("{name}: gate inputs must be regular files; materialize the link or submodule before running the gate"));
        }
        let link = if metadata.is_symlink() {
            let target = fs::read_link(&path).map_err(|e| e.to_string())?;
            let mut resolved = PathBuf::from(name).parent().unwrap().to_path_buf();
            for component in target.components() {
                match component {
                    Component::Normal(part) => resolved.push(part),
                    Component::CurDir => {},
                    Component::ParentDir if resolved.pop() => {},
                    _ => return Err(format!("{name}: link escapes the repository; use a relative source link within the tree")),
                }
            }
            Some((target, resolved.to_str().ok_or("link target is not UTF-8")?.to_string()))
        } else {
            None
        };
        #[cfg(unix)]
        let executable = {
            use std::os::unix::fs::PermissionsExt;
            !metadata.is_symlink() && metadata.permissions().mode() & 0o111 != 0
        };
        #[cfg(not(unix))]
        let executable = false;
        let bytes = match &link {
            Some((target, _)) => target.to_str().ok_or("link is not UTF-8")?.as_bytes().to_vec(),
            None => fs::read(&path).map_err(|e| format!("{name}: {e}"))?,
        };
        let fingerprint =
            digest([name.as_bytes(), &bytes, &[u8::from(executable), u8::from(link.is_some())]]);
        inputs.insert(name.to_string(), Input { bytes, executable, fingerprint, link });
    }
    for (name, input) in &inputs {
        if input.link.is_some() {
            let resolved = root
                .join(name)
                .canonicalize()
                .map_err(|e| format!("{name}: resolve source link: {e}"))?;
            let relative = resolved
                .strip_prefix(root)
                .map_err(|_| format!("{name}: link escapes the repository"))?
                .to_str()
                .ok_or("link target is not UTF-8")?;
            if !inputs.contains_key(relative)
                && !inputs.keys().any(|p| p.starts_with(&format!("{relative}/")))
            {
                return Err(format!("{name}: link target is not a source input; track its target before running the gate"));
            }
        }
    }
    Ok(inputs)
}

// Keep unchanged bytes and mtimes; Cargo's fingerprints invalidate only edited inputs.
pub(crate) fn sync_snapshot(inputs: &Inputs, source: &Path) -> Result<(), String> {
    fs::create_dir_all(source).map_err(|e| e.to_string())?;
    fn clean(directory: &Path, source: &Path, inputs: &Inputs) -> Result<(), String> {
        for entry in fs::read_dir(directory).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            let name = path.strip_prefix(source).unwrap().to_str().ok_or("non UTF-8 input")?;
            if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
                if inputs.contains_key(name) {
                    fs::remove_dir_all(&path).map_err(|e| e.to_string())?;
                } else {
                    clean(&path, source, inputs)?;
                    if fs::read_dir(&path).map_err(|e| e.to_string())?.next().is_none() {
                        fs::remove_dir(&path).map_err(|e| e.to_string())?;
                    }
                }
            } else {
                let keep = inputs.get(name).is_some_and(|input| {
                    if let Some((target, _)) = &input.link {
                        fs::read_link(&path).ok().as_ref() == Some(target)
                    } else {
                        !entry.file_type().is_ok_and(|t| t.is_symlink())
                            && fs::read(&path).is_ok_and(|b| b == input.bytes)
                    }
                });
                if !keep {
                    fs::remove_file(&path).map_err(|e| e.to_string())?;
                }
            }
        }
        Ok(())
    }
    clean(source, source, inputs)?;
    for (name, input) in inputs {
        let path = source.join(name);
        if fs::symlink_metadata(&path).is_err() {
            fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
            if let Some((target, _)) = &input.link {
                #[cfg(unix)]
                std::os::unix::fs::symlink(target, &path).map_err(|e| e.to_string())?;
            } else {
                fs::write(&path, &input.bytes).map_err(|e| e.to_string())?;
            }
        }
        #[cfg(unix)]
        if input.link.is_none() {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(
                &path,
                fs::Permissions::from_mode(if input.executable { 0o755 } else { 0o644 }),
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

pub(crate) fn digest<'a>(parts: impl IntoIterator<Item = &'a [u8]>) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    format!("{:x}", hash.finalize())
}

pub(crate) fn content_key(inputs: &Inputs, names: &BTreeSet<String>, identity: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(identity.as_bytes());
    for name in names {
        if let Some(input) = inputs.get(name) {
            hash.update(input.fingerprint.as_bytes());
        } else {
            hash.update(digest([b"absent".as_slice(), name.as_bytes()]).as_bytes());
        }
    }
    format!("{:x}", hash.finalize())
}
