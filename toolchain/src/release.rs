use super::{hex, io, refuse, unpack, Component, Manifest, Result, LIMIT, TARGET};
pub use exact_toolchain_api::{ReleaseHead, ReleaseReceipt};
use ring::signature::{UnparsedPublicKey, ED25519};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub const HEAD_FILE: &str = "head.json";
pub const HEAD_LIMIT: u64 = 512;
const RECORD_LIMIT: u64 = 64 * 1024;
pub const QUALIFICATION_LIMIT: u64 = 4 * 1024 * 1024;

#[derive(Deserialize)]
struct Archive {
    hash: String,
    archive_bytes: u64,
}

#[derive(Deserialize)]
pub struct CommitRecord {
    pub commit: String,
    target: String,
    #[serde(flatten)]
    core: Archive,
    parts: BTreeMap<String, Archive>,
}

pub fn read(path: &Path, limit: u64, kind: &str, code: &'static str) -> Result<Vec<u8>> {
    let reading = |e| refuse(code, format!("{kind}: {e}"));
    let file = File::open(path).map_err(reading)?;
    let metadata = file.metadata().map_err(reading)?;
    let size = metadata.len();
    let invalid = if kind == "head" {
        "toolchain.head-invalid"
    } else {
        code
    };
    if !metadata.is_file() || size > limit {
        return Err(refuse(
            invalid,
            format!("{kind} must be a regular file within {limit} bytes"),
        ));
    }
    let mut bytes = Vec::new();
    let mut reader = file.take(size);
    reader.read_to_end(&mut bytes).map_err(reading)?;
    if kind != "signing key" {
        observe("read", kind, bytes.len());
    }
    if bytes.len() as u64 != size || reader.get_ref().metadata().map_err(reading)?.len() != size {
        return Err(refuse(
            invalid,
            format!("{kind} changed; retry with a complete file"),
        ));
    }
    Ok(bytes)
}

pub fn observe(operation: &str, kind: &str, bytes: usize) {
    if cfg!(debug_assertions) && std::env::var_os("EXACT_TOOLCHAIN_WORK_COUNTS").is_some() {
        eprintln!("toolchain-{operation} {kind} {bytes}");
    }
}

pub fn commit_path(commit: &str) -> Result<PathBuf> {
    if !hex(commit, 40) {
        return Err(refuse(
            "toolchain.commit-invalid",
            "use a 40-digit commit hash",
        ));
    }
    Ok(Path::new("commits").join(format!("{commit}.json")))
}

pub fn read_record(root: &Path, path: &Path) -> Result<Vec<u8>> {
    read(
        &root.join(path),
        RECORD_LIMIT,
        "record",
        "toolchain.record-invalid",
    )
}

pub fn blob_path(hash: &str) -> PathBuf {
    PathBuf::from(format!("{hash}.tar.gz"))
}

pub fn read_blob(root: &Path, hash: &str) -> Result<Vec<u8>> {
    if !hex(hash, 64) {
        return Err(refuse(
            "toolchain.hash-mismatch",
            "expected a lowercase SHA-256 hash",
        ));
    }
    read(
        &root.join(blob_path(hash)),
        LIMIT,
        "archive",
        "toolchain.archive-unavailable",
    )
}

pub fn signature_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn decode<const N: usize>(value: &str) -> Option<[u8; N]> {
    if !hex(value, N * 2) {
        return None;
    }
    let mut bytes = [0; N];
    for (byte, pair) in bytes.iter_mut().zip(value.as_bytes().chunks_exact(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(bytes)
}

pub fn trusted_key() -> Result<[u8; 32]> {
    let pin = option_env!("EXACT_TOOLCHAIN_PUBLIC_KEY_HEX").map(str::to_owned);
    #[cfg(debug_assertions)]
    let pin = pin.or_else(|| std::env::var("EXACT_TOOLCHAIN_DEV_PUBLIC_KEY_HEX").ok());
    pin.and_then(|pin| decode(&pin)).ok_or_else(|| {
        refuse(
            "toolchain.key-unavailable",
            "use a build with a pinned Ed25519 public key",
        )
    })
}

pub fn signed_message(head: &ReleaseHead) -> String {
    format!(
        "exact-toolchain-head-v1\n{}\n{}\n{}\n{}\n{}\n",
        head.sequence, head.target, head.commit, head.record_sha256, head.core_sha256
    )
}

pub fn verify_head(bytes: &[u8], key: &[u8; 32]) -> Result<ReleaseHead> {
    let head: ReleaseHead =
        serde_json::from_slice(bytes).map_err(|e| refuse("toolchain.head-invalid", e))?;
    if head.sequence == 0
        || commit_path(&head.commit).is_err()
        || !hex(&head.record_sha256, 64)
        || !hex(&head.core_sha256, 64)
        || head.target.is_empty()
        || !head
            .target
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(refuse(
            "toolchain.head-invalid",
            "repair the signed head fields",
        ));
    }
    let bad_signature = || {
        refuse(
            "toolchain.head-signature",
            "verify the origin and its signing key",
        )
    };
    let signature = decode::<64>(&head.signature).ok_or_else(bad_signature)?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(signed_message(&head).as_bytes(), &signature)
        .map_err(|_| bad_signature())?;
    if head.target != TARGET {
        return Err(refuse(
            "toolchain.head-target",
            format!("use an origin for {TARGET}"),
        ));
    }
    Ok(head)
}

impl CommitRecord {
    pub fn parse(bytes: &[u8], commit: &str) -> Result<Self> {
        let invalid = |reason| refuse("toolchain.record-invalid", reason);
        let row: Self = serde_json::from_slice(bytes).map_err(|e| invalid(e.to_string()))?;
        if row.commit != commit
            || row.target != TARGET
            || row
                .archives()
                .any(|(_, a)| !hex(&a.hash, 64) || !(1..=LIMIT).contains(&a.archive_bytes))
            || row
                .parts
                .keys()
                .any(|name| !["javascript", "browser"].contains(&name.as_str()))
        {
            return Err(invalid(
                "repair the pack's commit, target or archive pins".into(),
            ));
        }
        Ok(row)
    }

    pub fn core_hash(&self) -> &str {
        &self.core.hash
    }

    fn archives(&self) -> impl Iterator<Item = (&str, &Archive)> {
        std::iter::once(("core", &self.core)).chain(
            self.parts
                .iter()
                .map(|(name, archive)| (name.as_str(), archive)),
        )
    }

    pub fn verify_archives(
        &self,
        root: &Path,
        mut accept: impl FnMut(PathBuf, Vec<u8>) -> Result<()>,
    ) -> Result<()> {
        for (name, archive) in self.archives() {
            let bytes = read_blob(root, &archive.hash)?;
            if bytes.len() as u64 != archive.archive_bytes {
                return Err(refuse(
                    "toolchain.hash-mismatch",
                    format!("{name} archive size differs"),
                ));
            }
            let (manifest, _) = unpack(&bytes, &archive.hash, TARGET)?;
            self.check_manifest(name, &manifest)?;
            accept(blob_path(&archive.hash), bytes)?;
        }
        Ok(())
    }

    fn check_manifest(&self, name: &str, manifest: &Manifest) -> Result<()> {
        let component = match name {
            "core" => Component::Core,
            "javascript" => Component::Javascript,
            "browser" => Component::Browser,
            _ => unreachable!("commit record validates part names"),
        };
        if manifest.commit != self.commit
            || manifest.component != component
            || (component == Component::Core
                && (manifest.parts.len() != self.parts.len()
                    || self.parts.iter().any(|(name, archive)| {
                        !manifest.parts.get(name).is_some_and(|part| {
                            part.sha256 == archive.hash
                                && part.archive_bytes == archive.archive_bytes
                        })
                    })))
        {
            return Err(refuse(
                "toolchain.manifest-mismatch",
                format!("{name} disagrees with the commit record"),
            ));
        }
        Ok(())
    }
}

pub fn staged_file(
    directory: &Path,
    bytes: &[u8],
    mode: fs::Permissions,
) -> Result<tempfile::NamedTempFile> {
    let mut stage = tempfile::NamedTempFile::new_in(directory).map_err(io)?;
    stage.write_all(bytes).map_err(io)?;
    stage.as_file().set_permissions(mode).map_err(io)?;
    stage.as_file().sync_all().map_err(io)?;
    Ok(stage)
}
