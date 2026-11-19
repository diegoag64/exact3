use exact_toolchain::release::{
    commit_path, observe, read, read_record, signature_hex, signed_message, staged_file,
    trusted_key, verify_head, CommitRecord, ReleaseHead, HEAD_FILE, HEAD_LIMIT,
    QUALIFICATION_LIMIT,
};
use exact_toolchain::{digest, Refusal, Result, TARGET};
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde::Deserialize;
use std::{
    fs::{self, File, Permissions},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
struct Gate {
    passed: bool,
}

#[derive(Deserialize)]
struct Qualification {
    schema: u32,
    revision: String,
    scope: String,
    host_os: String,
    host_arch: String,
    gate: Gate,
}

fn refusal(code: &'static str, reason: impl ToString) -> Refusal {
    Refusal {
        code,
        reason: reason.to_string(),
    }
}

fn io(reason: impl ToString) -> Refusal {
    refusal("toolchain.io", reason)
}

fn qualify(root: &Path, file: &Path, commit: &str) -> Result<()> {
    let unqualified = || {
        refusal(
            "toolchain.unqualified",
            format!("{commit}: supply its passing integrated qualification"),
        )
    };
    let name = file.file_name().expect("commit path has a filename");
    let bytes = read(
        &root.join(name),
        QUALIFICATION_LIMIT,
        "qualification",
        "toolchain.unqualified",
    )
    .map_err(|_| unqualified())?;
    let record: Qualification = serde_json::from_slice(&bytes).map_err(|_| unqualified())?;
    if record.schema != 1
        || !record.gate.passed
        || record.revision != commit
        || record.scope != "default-features/current-host"
        || record.host_os != "linux"
        || record.host_arch != "x86_64"
    {
        return Err(unqualified());
    }
    Ok(())
}

fn precondition(origin: &Path, expected: &str, key: &[u8; 32]) -> Result<u64> {
    let path = origin.join(HEAD_FILE);
    let current = if path.try_exists().map_err(io)? {
        Some(read(&path, HEAD_LIMIT, "head", "toolchain.head-invalid")?)
    } else {
        None
    };
    let tag = current
        .as_ref()
        .map_or_else(|| "absent".into(), |bytes| digest(bytes));
    if tag != expected {
        return Err(refusal(
            "toolchain.head-conflict",
            "read the current head and retry the conditional publish",
        ));
    }
    let sequence = match current {
        Some(bytes) => verify_head(&bytes, key)?.sequence,
        None => 0,
    };
    sequence.checked_add(1).ok_or_else(|| {
        refusal(
            "toolchain.head-invalid",
            "sequence is exhausted; use a new stream",
        )
    })
}

fn prepare_object(
    writes: &mut Vec<(PathBuf, tempfile::NamedTempFile)>,
    origin: &Path,
    path: &Path,
    bytes: &[u8],
) -> Result<()> {
    let dest = origin.join(path);
    if dest.try_exists().map_err(io)? {
        let previous = read(
            &dest,
            bytes.len() as u64,
            "immutable",
            "toolchain.immutable-conflict",
        )?;
        if previous != bytes {
            return Err(refusal(
                "toolchain.immutable-conflict",
                format!("{} is write-once", path.display()),
            ));
        }
    } else {
        writes.push((
            dest,
            staged_file(origin, bytes, Permissions::from_mode(0o644))?,
        ));
    }
    Ok(())
}

fn publish(
    pack: &Path,
    qualifications: &Path,
    origin: &Path,
    commit: &str,
    expected: &str,
    key: &Path,
) -> Result<ReleaseHead> {
    let path = commit_path(commit)?;
    qualify(qualifications, &path, commit)?;
    let lock = File::open(origin).map_err(io)?;
    if !lock.metadata().map_err(io)?.is_dir() {
        return Err(refusal(
            "toolchain.origin-invalid",
            "use an existing directory origin",
        ));
    }
    lock.lock().map_err(io)?;
    let trusted = trusted_key()?;
    let sequence = precondition(origin, expected, &trusted)?;
    let key_bytes = read(key, 4096, "signing key", "toolchain.key-unavailable")?;
    let key = Ed25519KeyPair::from_pkcs8_maybe_unchecked(&key_bytes).map_err(|_| {
        refusal(
            "toolchain.key-unavailable",
            "use an Ed25519 PKCS#8 private key",
        )
    })?;
    if key.public_key().as_ref() != trusted {
        return Err(refusal(
            "toolchain.key-unavailable",
            "use the private key that matches the pinned public key",
        ));
    }
    let record = read_record(pack, &path)?;
    let parsed = CommitRecord::parse(&record, commit)?;
    let mut writes = Vec::new();
    parsed.verify_archives(pack, |name, bytes| {
        prepare_object(&mut writes, origin, &name, &bytes)
    })?;
    prepare_object(&mut writes, origin, &path, &record)?;
    let mut head = ReleaseHead {
        sequence,
        target: TARGET.into(),
        commit: commit.into(),
        record_sha256: digest(&record),
        core_sha256: parsed.core_hash().into(),
        signature: String::new(),
    };
    head.signature = signature_hex(key.sign(signed_message(&head).as_bytes()).as_ref());
    let bytes = serde_json::to_vec(&head).map_err(io)?;
    verify_head(&bytes, &trusted)?;
    if bytes.len() as u64 > HEAD_LIMIT {
        return Err(refusal(
            "toolchain.head-invalid",
            "keep the signed head within 512 bytes",
        ));
    }
    let stage = staged_file(origin, &bytes, Permissions::from_mode(0o644))?;
    fs::create_dir_all(origin.join("commits")).map_err(io)?;
    for (path, staged) in writes {
        observe(
            "write",
            "immutable",
            staged.as_file().metadata().map_err(io)?.len() as usize,
        );
        staged.persist_noclobber(path).map_err(io)?;
    }
    File::open(origin.join("commits"))
        .and_then(|dir| dir.sync_all())
        .map_err(io)?;
    lock.sync_all().map_err(io)?;
    observe("write", "head", bytes.len());
    stage.persist(origin.join(HEAD_FILE)).map_err(io)?;
    Ok(head)
}

fn run() -> Result<ReleaseHead> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [pack, qualifications, origin, commit, expected, private] = args.as_slice() else {
        return Err(refusal(
            "toolchain.usage",
            "use PACK QUALIFICATIONS ORIGIN COMMIT HEAD_SHA256_OR_ABSENT PRIVATE_KEY_DER",
        ));
    };
    publish(
        pack.as_ref(),
        qualifications.as_ref(),
        origin.as_ref(),
        commit,
        expected,
        private.as_ref(),
    )
}

fn main() {
    match run() {
        Ok(head) => println!("Published {} at sequence {}", head.commit, head.sequence),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(3);
        }
    }
}
