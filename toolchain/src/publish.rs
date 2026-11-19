use exact_toolchain::local::{directory, separate, Places};
use exact_toolchain::release::{
    blob_path, commit_path, observe, read, read_at, read_record, signature_hex, signed_message,
    staged_file, trusted_key, unix_time, verify_head, CommitRecord, ReleaseHead, HEAD_FILE,
    HEAD_LIMIT, QUALIFICATION_LIMIT, RECORD_LIMIT,
};
use exact_toolchain::{digest, hold, Refusal, Result, TARGET};
use ring::signature::{Ed25519KeyPair, KeyPair};
use rustix::fs::CWD;
use serde::Deserialize;
use std::{
    ffi::OsString,
    fs::{self, File, Permissions},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};
mod ledger;
mod origin;
use ledger::Ledger;
use origin::{create_commits, look, Held, Staged};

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
    record_sha256: Option<String>,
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

fn qualify(root: &Path, file: &Path, commit: &str) -> Result<Option<String>> {
    let unqualified = || {
        refusal(
            "toolchain.unqualified",
            format!("{commit}: supply its passing integrated qualification"),
        )
    };
    let bytes = read(
        &root.join(file),
        QUALIFICATION_LIMIT,
        "qualification",
        "toolchain.unqualified",
    )
    .map_err(|_| unqualified())?;
    let record: Qualification = serde_json::from_slice(&bytes).map_err(|_| unqualified())?;
    for (valid, code, fix) in [
        (
            record.schema == 1,
            "toolchain.qualification-schema",
            "schema 1",
        ),
        (
            record.revision == commit,
            "toolchain.qualification-revision",
            "the requested revision",
        ),
        (
            record.scope == "default-features/current-host",
            "toolchain.qualification-scope",
            "the default-features/current-host scope",
        ),
        (
            record.host_os == "linux" && record.host_arch == "x86_64",
            "toolchain.qualification-host",
            "a Linux x86-64 host",
        ),
    ] {
        if !valid {
            return Err(refusal(
                code,
                format!("{commit}: supply an integrated qualification for {fix}"),
            ));
        }
    }
    if !record.gate.passed {
        return Err(unqualified());
    }
    Ok(record.record_sha256)
}

const STRAY_HEAD: &str = "remove head.json from the origin: this signer's ledger is empty and the file there does not verify under this key";
const REPAIR: &str =
    "republish the last signer ledger head with --repair-head ORIGIN PRIVATE_KEY_DER";
const LEDGER_FORK: &str = "restore the signer ledger that signed the origin's head, or retire this key and start a new stream: the origin serves a head this key signed that disagrees with the ledger's row at its sequence";
const LEDGER_BEHIND: &str = "restore a signer ledger that contains the origin head's sequence, or retire this key and start a new stream: the origin serves a head this key signed that the ledger does not hold";

const HEAD_UNREAD: &str = "the origin's head.json was not read whole and stable, so what this key signed there is not known: nothing is advised and nothing was written";

/// What is at the head's name, read once: nothing, or a regular file within the head's size
/// that was read whole and stable. Anything else is neither, since this key may have signed
/// what was there: one refusal, whatever stopped the read.
fn served(origin: &File) -> Result<Option<Vec<u8>>> {
    let path = Path::new(HEAD_FILE);
    if matches!(look(origin, path), Ok(Held::Nothing)) {
        return Ok(None);
    }
    let read = read_at(origin, path, HEAD_LIMIT, "head", "toolchain.io");
    read.map(Some)
        .map_err(|_| refusal("toolchain.io", HEAD_UNREAD))
}

/// Whether the origin's bytes are the ledger's last row. A head this key signed at a
/// sequence the ledger does not hold (past its last row, or over an empty ledger), or with
/// another message than the row at its sequence, is refused: nothing moves a stream back or
/// signs a sequence twice, and nothing adopts the origin's head.
fn agrees(served: &[u8], key: &[u8; 32], ledger: &Ledger) -> Result<bool> {
    let Ok(head) = verify_head(served, key) else {
        return Ok(false);
    };
    let row = ledger.heads.get((head.sequence as usize).wrapping_sub(1));
    if row.map(signed_message) != Some(signed_message(&head)) {
        let reason = row.map_or(LEDGER_BEHIND, |_| LEDGER_FORK);
        return Err(refusal("toolchain.ledger-behind", reason));
    }
    Ok(ledger.last() == Some(&head))
}

fn precondition(origin: &File, expected: &str, key: &[u8; 32], ledger: &Ledger) -> Result<()> {
    // Whatever is at the name and is no head of this key differs from the ledger: repair it,
    // or with no row to repair from, remove it.
    let current = served(origin)?;
    let (held, last) = (|bytes| agrees(bytes, key, ledger), ledger.last());
    let matches = current.as_deref().map_or(Ok(last.is_none()), held)?;
    if !matches {
        let fix = if last.is_some() { REPAIR } else { STRAY_HEAD };
        return Err(refusal("toolchain.head-ledger-mismatch", fix));
    }
    let tag = current.as_deref().map_or_else(|| "absent".into(), digest);
    if tag != expected {
        return Err(refusal(
            "toolchain.head-conflict",
            "read the current head and retry the conditional publish",
        ));
    }
    Ok(())
}

/// The verified objects of one commit record, staged where the origin does not hold them.
struct Objects<'a> {
    origin: &'a File,
    path: PathBuf,
    record: &'a [u8],
    parsed: CommitRecord,
    archives: Vec<Pending<'a>>,
}

/// Verified bytes staged for a name the origin lacks or holds with something else: the name,
/// the stage, its size, and what this run saw there: bytes it read, or an object it did not.
struct Pending<'a>(PathBuf, Staged<'a>, usize, Option<&'static str>);

impl<'a> Pending<'a> {
    fn new(origin: &'a File, held: &File, path: PathBuf, bytes: &[u8]) -> Result<Option<Self>> {
        let size = bytes.len();
        let read = || read_at(held, &path, size as u64, "immutable", "toolchain.io");
        // Other bytes are known from a size or a comparison; nothing else is said of bytes.
        let seen = match look(held, &path)? {
            Held::Nothing => None,
            Held::File(held) if held != size as u64 => Some("other bytes"),
            Held::File(_) => match read() {
                Ok(held) if held == bytes => return Ok(None),
                Ok(_) => Some("other bytes"),
                Err(_) => Some("something else"),
            },
            Held::Other => Some("something else"),
        };
        let staged = Staged::new(origin, bytes)?;
        Ok(Some(Self(path, staged, size, seen)))
    }

    /// The operator is told of each object this run saw holding something else. One planted
    /// between that look and the rename is replaced without a line.
    fn install(self, directory: &File, shown: &str) -> Result<()> {
        let Self(path, staged, size, seen) = self;
        observe("write", "immutable", size);
        staged.install(directory, &path)?;
        if let Some(seen) = seen {
            println!("Replaced {shown}{}: the origin held {seen}", path.display());
        }
        Ok(())
    }
}

/// Verifies each archive against the authenticated record, size first, from the pack when
/// one is given and from the origin otherwise. Nothing under a published name changes here.
fn prepare<'a>(
    origin: &'a File,
    pack: Option<&File>,
    commit: &str,
    record: &'a [u8],
) -> Result<Objects<'a>> {
    let parsed = CommitRecord::parse(record, commit)?;
    let mut archives = Vec::new();
    parsed.verify_archives(pack.unwrap_or(origin), |archive| {
        let name = blob_path(&archive.hash);
        if pack.is_some() {
            archives.extend(Pending::new(origin, origin, name, &archive.bytes)?);
        }
        Ok(())
    })?;
    Ok(Objects {
        origin,
        path: commit_path(commit)?,
        record,
        parsed,
        archives,
    })
}

impl Objects<'_> {
    /// A missing or changed object is replaced by its verified bytes.
    fn install(self) -> Result<()> {
        let commits = create_commits(self.origin)?;
        let record = Pending::new(self.origin, &commits, self.path, self.record)?;
        for archive in self.archives {
            archive.install(self.origin, "")?;
        }
        if let Some(record) = record {
            record.install(&commits, "commits/")?;
        }
        commits.sync_all().map_err(io)?;
        self.origin.sync_all().map_err(io)
    }
}

/// The last ledger row is durable. A signed head is written under the origin only against
/// one, and only the ledger's append and the signer's settling make one.
struct Durable;

fn expose(origin: &File, head: &[u8], _row: Durable) -> Result<()> {
    observe("write", "head", head.len());
    let path = Path::new(HEAD_FILE);
    let odd = matches!(look(origin, path)?, Held::Other);
    Staged::new(origin, head)?.replace(path)?;
    if odd {
        println!("Replaced {HEAD_FILE}: the origin held something else");
    }
    Ok(())
}

fn sync(path: &Path) -> Result<()> {
    observe("sync", &path.to_string_lossy(), 1);
    let file = File::open(path).map_err(io)?;
    file.sync_all().map_err(io)
}

struct Signer {
    directory: File,
    path: PathBuf,
    records: PathBuf,
    key: Ed25519KeyPair,
    trusted: [u8; 32],
    ledger: Ledger,
}

impl Signer {
    fn record_path(&self, hash: &str) -> PathBuf {
        self.records.join(format!("{hash}.json"))
    }

    /// The record a ledger row signed, from the signer's own copy.
    fn record(&self, row: &ReleaseHead) -> Result<Vec<u8>> {
        let path = self.record_path(&row.record_sha256);
        let lost = || {
            format!("restore {} from the backup kept with the signer ledger, or publish the commit's pack again", path.display())
        };
        read(&path, RECORD_LIMIT, "signer record", "toolchain.io")
            .ok()
            .filter(|bytes| digest(bytes) == row.record_sha256)
            .ok_or_else(|| refusal("toolchain.signer-record", lost()))
    }

    /// A copy found equal is synced like a new one: a stopped attempt may have left it.
    fn keep(&self, hash: &str, record: &[u8]) -> Result<()> {
        let path = self.record_path(hash);
        if !fs::read(&path).is_ok_and(|kept| kept == record) {
            fs::create_dir_all(&self.records).map_err(io)?;
            staged_file(&self.records, record, Permissions::from_mode(0o600))?
                .persist(&path)
                .map_err(io)?;
        }
        self.settle(&path).map(|_| ())
    }

    /// Syncs a signer file and the names it is reached by: a stopped publisher may have
    /// left any of them visible and not durable.
    fn settle(&self, file: &Path) -> Result<Durable> {
        let home = self.path.parent().expect("the ledger has a directory");
        [file, &self.records, home].into_iter().try_for_each(sync)?;
        Ok(Durable)
    }
}

/// Resolves the origin, the signer's directory and the others, refusing any that overlap.
fn places(origin: &Path, key: &Path, others: &[Option<&Path>]) -> Result<(PathBuf, Places)> {
    let key = fs::canonicalize(key).map_err(io)?;
    let key_dir = key
        .parent()
        .ok_or_else(|| io("signing key needs a directory"))?;
    let mut directories = vec![origin, key_dir];
    directories.extend(others.iter().flatten());
    let places = separate(&directories, None)?;
    Ok((key, places))
}

/// Locks the signer's directory, then the origin, through the paths that were checked.
fn open_signer(places: &Places, key: &Path) -> Result<(Signer, File)> {
    let key_dir = places.path(1);
    let root = directory(CWD, places.path(0))?;
    let signer_lock = File::open(key_dir).map_err(io)?;
    signer_lock.lock().map_err(io)?;
    let mut name: OsString = key
        .file_name()
        .ok_or_else(|| io("name the signing key file"))?
        .into();
    let mut records = name.clone();
    name.push(".ledger");
    records.push(".records");
    let ledger_path = key_dir.join(name);
    let trusted = trusted_key()?;
    let key_bytes = read(key, 4096, "signing key", "toolchain.key-unavailable")?;
    let key = Ed25519KeyPair::from_pkcs8_maybe_unchecked(&key_bytes).map_err(|_| {
        refusal(
            "toolchain.key-unavailable",
            "use an Ed25519 PKCS#8 private key",
        )
    })?;
    if key.public_key().as_ref() != trusted {
        return Err(refusal(
            "toolchain.key-mismatch",
            "use the private key that matches the pinned public key",
        ));
    }
    let ledger = Ledger::load(&ledger_path, &trusted)?;
    root.lock().map_err(io)?;
    let signer = Signer {
        directory: signer_lock,
        path: ledger_path,
        records: key_dir.join(records),
        key,
        trusted,
        ledger,
    };
    Ok((signer, root))
}

fn publish(
    pack: Option<&Path>,
    qualifications: &Path,
    origin: &Path,
    commit: &str,
    expected: &str,
    key: &Path,
) -> Result<ReleaseHead> {
    let path = commit_path(commit)?;
    let (key, places) = places(origin, key, &[Some(qualifications), pack])?;
    let qualified = qualify(places.path(2), &path, commit)?;
    let (mut signer, lock) = open_signer(&places, &key)?;
    let last = signer.ledger.last();
    precondition(&lock, expected, &signer.trusted, &signer.ledger)?;
    let sequence = signer.ledger.next_sequence()?;
    let known = signer.ledger.recorded(commit);
    let pack = pack.map(|_| directory(CWD, places.path(3))).transpose()?;
    let record = match (&pack, known) {
        (Some(pack), _) => read_record(pack, &path)?,
        (None, Some(row)) => signer.record(row)?,
        (None, None) => {
            return Err(refusal(
                "toolchain.withdrawal-unauthenticated",
                "this signer never published that commit: publish its trusted pack",
            ))
        }
    };
    let record_hash = digest(&record);
    if known.is_some_and(|row| row.record_sha256 != record_hash) {
        return Err(refusal(
            "toolchain.immutable-conflict",
            "this commit already has a signed record with other bytes",
        ));
    }
    if qualified.is_some_and(|hash| hash != record_hash) {
        return Err(refusal(
            "toolchain.qualification-record",
            "supply the pack whose commit record the qualification names",
        ));
    }
    let objects = prepare(&lock, pack.as_ref(), commit, &record)?;
    // A clock that once ran ahead does not lock the signer out: time repeats, never goes back.
    let now = unix_time()?;
    let signed_at = last.map_or(now, |last| now.max(last.signed_at));
    if signed_at > now {
        eprintln!("Warning: the signer's clock reads {now}, earlier than the last signed head's time {signed_at}; signing {signed_at}");
    }
    let mut head = ReleaseHead {
        sequence,
        signed_at,
        target: TARGET.into(),
        commit: commit.into(),
        record_sha256: record_hash,
        core_sha256: objects.parsed.core_hash().into(),
        signature: String::new(),
    };
    head.signature = signature_hex(signer.key.sign(signed_message(&head).as_bytes()).as_ref());
    let bytes = serde_json::to_vec(&head).map_err(io)?;
    verify_head(&bytes, &signer.trusted)?;
    if bytes.len() as u64 > HEAD_LIMIT {
        return Err(refusal(
            "toolchain.head-invalid",
            "keep the signed head within 512 bytes",
        ));
    }
    signer.keep(&head.record_sha256, &record)?;
    objects.install()?;
    places.confirm()?;
    // No signed head exists outside the signer's directory before its ledger row is durable.
    let durable = signer
        .ledger
        .append(&signer.path, &signer.directory, &bytes)?;
    expose(&lock, &bytes, durable)?;
    Ok(head)
}

/// Restores the last ledger row's head after authenticating the objects it names.
fn repair(origin: &Path, key: &Path, pack: Option<&Path>) -> Result<ReleaseHead> {
    let (key, places) = places(origin, key, &[pack])?;
    let (signer, lock) = open_signer(&places, &key)?;
    let last = signer.ledger.last();
    if let Some(bytes) = served(&lock)? {
        agrees(&bytes, &signer.trusted, &signer.ledger)?;
    }
    let head = last.ok_or_else(|| {
        refusal(
            "toolchain.ledger-empty",
            "publish a trusted pack before repairing the head",
        )
    })?;
    let record = signer.record(head)?;
    // The row may be one whose rename a stopped publisher never made durable.
    let durable = signer.settle(&signer.path)?;
    let pack = pack.map(|_| directory(CWD, places.path(2))).transpose()?;
    prepare(&lock, pack.as_ref(), &head.commit, &record)?.install()?;
    hold("head");
    places.confirm()?;
    let bytes = serde_json::to_vec(head).map_err(io)?;
    expose(&lock, &bytes, durable)?;
    Ok(head.clone())
}

fn run() -> Result<ReleaseHead> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [flag, origin, key, pack @ ..] if flag == "--repair-head" && pack.len() <= 1 => {
            repair(origin.as_ref(), key.as_ref(), pack.first().map(Path::new))
        }
        [pack, qualifications, origin, commit, expected, private] => publish(
            (pack != "--withdraw").then(|| Path::new(pack)),
            qualifications.as_ref(),
            origin.as_ref(),
            commit,
            expected,
            private.as_ref(),
        ),
        _ => Err(refusal(
            "toolchain.usage",
            "use PACK_OR_--withdraw QUALIFICATIONS ORIGIN COMMIT HEAD_SHA256_OR_ABSENT PRIVATE_KEY_DER, or --repair-head ORIGIN PRIVATE_KEY_DER [PACK]",
        )),
    }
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
