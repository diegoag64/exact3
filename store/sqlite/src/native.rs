use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use exact_store_api::{
    validate_key, Batch, Bound, Durability, Epoch, Range, Refusal, Space, Store, StoreDirectory,
    Value, MAX_KEY_BYTES, RESERVED_PREFIX,
};
use rusqlite::{
    params, Connection, ErrorCode, OpenFlags, OptionalExtension, Row, TransactionBehavior,
    TransactionState,
};

const FILE: &str = "store.sqlite";
const LOCK: &str = "store.sqlite-lock";
const STAGED: [&str; 4] = [
    "store.sqlite-new",
    "store.sqlite-new-wal",
    "store.sqlite-new-shm",
    "store.sqlite-new-journal",
];
const WAL: &str = "store.sqlite-wal";
const SIDECARS: [&str; 3] = [WAL, "store.sqlite-shm", "store.sqlite-journal"];
const RW: OpenFlags = OpenFlags::SQLITE_OPEN_READ_WRITE;
const CREATE: &str = "CREATE TABLE kv (k BLOB PRIMARY KEY, v BLOB NOT NULL) WITHOUT ROWID";
const GET: &str = "SELECT v FROM kv WHERE k = ?1";
const PUT: &str = "INSERT OR REPLACE INTO kv (k,v) VALUES (?1,?2)";
const DELETE: &str = "DELETE FROM kv WHERE k = ?1";
const APPLICATION_ID: u32 = u32::from_be_bytes(*b"EXST");
const FORMAT: u32 = 1;
const EPOCH_KEY: &[u8] = RESERVED_PREFIX;
const MAX_WAL_PAGES: u64 = 256;
const WAL_HEADER: u64 = 32;
const FRAME_HEADER: u64 = 24;
const WAL_STATE: &str = "PRAGMA wal_checkpoint(NOOP)";
const PASSIVE: &str = "PRAGMA wal_checkpoint(PASSIVE)";
const TRUNCATE: &str = "PRAGMA wal_checkpoint(TRUNCATE)";

pub struct Sqlite {
    db: Connection,
    epoch: Epoch,
    durability: Durability,
    wal_limit: u64,
    dir: PathBuf,
    lease: File,
}

pub struct SqliteDirectory;

impl StoreDirectory for SqliteDirectory {
    type Handle = Sqlite;

    fn open(&self, dir: &Path, epoch: Epoch) -> Result<Sqlite, Refusal> {
        open(dir, epoch, |_| {})
    }

    fn close(&self, store: Sqlite) -> Result<(), Refusal> {
        close(store.db)?;
        store.lease.unlock().map_err(io_refusal)
    }

    /// The caller closes all handles before destroying the directory.
    fn destroy(&self, dir: &Path) -> Result<(), Refusal> {
        let path = dir.join(FILE);
        if !path.try_exists().map_err(io_refusal)? {
            return Ok(());
        }
        let lease = open_lease(dir, &path)?;
        lease.try_lock().map_err(|error| io_refusal(error.into()))?;
        if !read_format(&path)? {
            return Ok(());
        }
        let db = connect(&path, RW)?;
        set_journal(&db, "PRAGMA journal_mode=DELETE", "delete")?;
        close(db)?;
        fs::remove_file(path).map_err(io_refusal)?;
        sync_directory(dir)
    }
}

fn open(dir: &Path, epoch: Epoch, stage: impl Fn(&str)) -> Result<Sqlite, Refusal> {
    fs::create_dir_all(dir).map_err(io_refusal)?;
    let path = dir.join(FILE);
    let lease = open_lease(dir, &path)?;
    match lease.try_lock() {
        Ok(()) => {
            let exists = read_format(&path)?;
            for name in STAGED {
                remove_file(&dir.join(name))?;
            }
            if !exists {
                for name in SIDECARS {
                    if dir.join(name).try_exists().map_err(io_refusal)? {
                        return Err(damaged("database missing with a sidecar present"));
                    }
                }
                create(dir, epoch, stage)?;
            }
            lease.unlock().map_err(io_refusal)?;
        }
        Err(TryLockError::WouldBlock) => {}
        Err(TryLockError::Error(error)) => return Err(io_refusal(error)),
    }
    lease
        .try_lock_shared()
        .map_err(|error| io_refusal(error.into()))?;
    if !path.try_exists().map_err(io_refusal)? {
        return Err(Refusal::Busy);
    }
    let mut db = connect(&path, RW)?;
    // Closing a raw descriptor on POSIX can drop SQLite's locks in this process.
    // A live store has already passed the file check under its exclusive lease.
    let application = scalar::<i32>(&db, "PRAGMA application_id")? as u32;
    let version = scalar::<i32>(&db, "PRAGMA user_version")? as u32;
    check_format(application, version)?;
    if scalar::<String>(&db, "PRAGMA journal_mode")? != "wal" {
        let (recorded, _) = read_epoch(&db)?;
        check_epoch(epoch, recorded)?;
        set_journal(&db, "PRAGMA journal_mode=WAL", "wal")?;
    }
    const SCHEMA: &str = "SELECT sql FROM sqlite_schema WHERE type='table' AND name='kv' AND (SELECT count(*) FROM sqlite_schema)=1";
    let page_size = u64::from(scalar::<u32>(&db, "PRAGMA page_size")?);
    let tx = immediate(&mut db)?;
    if scalar::<String>(&tx, SCHEMA)? != CREATE {
        return Err(damaged("store schema is missing or damaged"));
    }
    let (recorded, stamp) = read_epoch(&tx)?;
    check_epoch(epoch, recorded)?;
    if recorded != epoch {
        write_epoch(&tx, epoch, stamp)?;
    }
    tx.commit().refusal()?;
    Ok(Sqlite {
        db,
        epoch,
        durability: Durability::Strict,
        wal_limit: WAL_HEADER + MAX_WAL_PAGES * (FRAME_HEADER + page_size),
        dir: dir.to_owned(),
        lease,
    })
}

fn connect(path: &Path, flags: OpenFlags) -> Result<Connection, Refusal> {
    let db = Connection::open_with_flags(path, flags).refusal()?;
    db.busy_timeout(std::time::Duration::ZERO).refusal()?;
    const SETTINGS: &str = "PRAGMA synchronous=FULL; PRAGMA fullfsync=ON; PRAGMA checkpoint_fullfsync=ON; PRAGMA wal_autocheckpoint=0; PRAGMA journal_size_limit=0";
    db.execute_batch(SETTINGS).refusal()?;
    Ok(db)
}

fn create(dir: &Path, epoch: Epoch, stage: impl Fn(&str)) -> Result<(), Refusal> {
    let path = dir.join(STAGED[0]);
    let mut db = connect(&path, RW | OpenFlags::SQLITE_OPEN_CREATE)?;
    stage("created");
    let tx = db.transaction().refusal()?;
    tx.execute_batch(CREATE).refusal()?;
    let id = APPLICATION_ID;
    tx.pragma_update(None, "application_id", id).refusal()?;
    tx.pragma_update(None, "user_version", FORMAT).refusal()?;
    write_epoch(&tx, epoch, 0)?;
    stage("uncommitted");
    tx.commit().refusal()?;
    set_journal(&db, "PRAGMA journal_mode=WAL", "wal")?;
    stage("committed");
    close(db)?;
    stage("closed");
    fs::rename(path, dir.join(FILE)).map_err(io_refusal)?;
    stage("renamed");
    sync_directory(dir)
}

fn set_journal(db: &Connection, pragma: &str, mode: &str) -> Result<(), Refusal> {
    (scalar::<String>(db, pragma)? == mode)
        .then_some(())
        .ok_or(Refusal::Busy)
}

fn close(db: Connection) -> Result<(), Refusal> {
    db.close().map_err(|(_, error)| sqlite_refusal(error))
}

fn check_epoch(requested: Epoch, recorded: Epoch) -> Result<(), Refusal> {
    (requested >= recorded)
        .then_some(())
        .ok_or(Refusal::Superseded {
            requested,
            recorded,
        })
}

fn open_lease(dir: &Path, path: &Path) -> Result<File, Refusal> {
    let lock = dir.join(LOCK);
    if path.try_exists().map_err(io_refusal)? && !lock.try_exists().map_err(io_refusal)? {
        read_format(path)?;
    }
    // Keep the lease's inode in place across a destroy and a subsequent open.
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    options.open(lock).map_err(io_refusal)
}

fn sync_directory(dir: &Path) -> Result<(), Refusal> {
    #[cfg(not(windows))]
    let directory = File::open(dir);
    #[cfg(windows)]
    let directory = {
        use std::os::windows::fs::OpenOptionsExt;
        const BACKUP_SEMANTICS: u32 = 0x0200_0000;
        OpenOptions::new()
            .write(true)
            .custom_flags(BACKUP_SEMANTICS)
            .open(dir)
    };
    directory
        .map_err(io_refusal)?
        .sync_all()
        .map_err(io_refusal)
}

fn remove_file(path: &Path) -> Result<(), Refusal> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io_refusal(error)),
    }
}

fn read_format(path: &Path) -> Result<bool, Refusal> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.is_file() => return Err(Refusal::NotAByteStore),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(io_refusal(error)),
    }
    let mut header = Vec::with_capacity(100);
    let file = File::open(path).map_err(io_refusal)?;
    file.take(100)
        .read_to_end(&mut header)
        .map_err(io_refusal)?;
    if header.get(68..72) != Some(&APPLICATION_ID.to_be_bytes()) {
        return Err(Refusal::NotAByteStore);
    }
    if header.len() != 100 || !header.starts_with(b"SQLite format 3\0") {
        return Err(damaged("invalid SQLite store header"));
    }
    let version = u32::from_be_bytes([header[60], header[61], header[62], header[63]]);
    check_format(APPLICATION_ID, version)?;
    Ok(true)
}

fn check_format(application: u32, version: u32) -> Result<(), Refusal> {
    match (application, version) {
        (APPLICATION_ID, FORMAT) => Ok(()),
        (APPLICATION_ID, version) => Err(Refusal::UnsupportedFormat { version }),
        _ => Err(Refusal::NotAByteStore),
    }
}

impl Store for Sqlite {
    fn get(&self, key: &[u8]) -> Result<Option<Value>, Refusal> {
        validate_key(key).and_then(|()| read(&self.db, key))
    }

    fn get_many(&self, keys: &[&[u8]]) -> Result<Vec<Option<Value>>, Refusal> {
        for key in keys {
            validate_key(key)?;
        }
        if self.db.transaction_state(Some("main")).refusal()? != TransactionState::None {
            return read_many(&self.db, keys);
        }
        let tx = self.db.unchecked_transaction().refusal()?;
        let values = read_many(&tx, keys)?;
        tx.commit().refusal()?;
        Ok(values)
    }

    fn range(&self, range: Range<'_>, visit: &mut Visitor<'_>) -> Result<(), Refusal> {
        if !range.has_entries()? {
            return Ok(());
        }
        let lo = bound(range.lo, &[]);
        let hi = bound(range.hi, &[255; MAX_KEY_BYTES + 1]);
        let sql = RANGE_SQL[usize::from(range.reverse)];
        let limit = range.limit.min(i64::MAX as usize) as i64;
        visit_rows(&self.db, sql, lo, hi, limit, visit)
    }

    fn commit(&mut self, batch: &Batch, durability: Durability) -> Result<(), Refusal> {
        // A batch may cross the threshold once. Further commits require a reset.
        if file_bytes(&self.dir, WAL)? > self.wal_limit && checkpoint(&self.db, TRUNCATE)? {
            return Err(Refusal::Busy);
        }
        if self.durability != durability {
            synchronous(&self.db, durability)?;
            self.durability = durability;
        }
        let tx = immediate(&mut self.db)?;
        let (recorded, stamp) = read_epoch(&tx)?;
        if self.epoch != recorded {
            return Err(Refusal::Superseded {
                requested: self.epoch,
                recorded,
            });
        }
        {
            let mut put = tx.prepare_cached(PUT).refusal()?;
            let mut delete = tx.prepare_cached(DELETE).refusal()?;
            for (key, value) in batch.entries() {
                if let Some(value) = value {
                    put.execute(params![key, value]).refusal()?;
                } else {
                    delete.execute([key]).refusal()?;
                }
            }
        }
        if durability == Durability::Strict {
            write_epoch(&tx, self.epoch, stamp)?;
        }
        tx.commit().refusal()
    }

    fn maintain(&mut self) -> Result<bool, Refusal> {
        Ok(checkpoint(&self.db, WAL_STATE)? && checkpoint(&self.db, PASSIVE)?)
    }

    fn space(&self) -> Result<Space, Refusal> {
        let reclaimable = file_bytes(&self.dir, WAL)?;
        let disk = reclaimable
            .saturating_add(file_bytes(&self.dir, FILE)?)
            .saturating_add(file_bytes(&self.dir, SIDECARS[1])?)
            .saturating_add(file_bytes(&self.dir, SIDECARS[2])?);
        Ok(Space {
            disk,
            reclaimable,
            allowance: None,
        })
    }
}

fn checkpoint(db: &Connection, pragma: &str) -> Result<bool, Refusal> {
    let mut query = db.prepare_cached(pragma).refusal()?;
    query
        .query_row([], |row| {
            let busy: bool = row.get(0)?;
            let frames: i64 = row.get(1)?;
            Ok(busy || frames > row.get::<_, i64>(2)?)
        })
        .refusal()
}

fn file_bytes(dir: &Path, name: &str) -> Result<u64, Refusal> {
    match fs::metadata(dir.join(name)) {
        Ok(metadata) => Ok(metadata.len()),
        Err(error) if error.kind() == io::ErrorKind::NotFound && name != FILE => Ok(0),
        Err(error) => Err(io_refusal(error)),
    }
}

fn bound<'a>(bound: Bound<&'a [u8]>, open: &'a [u8]) -> (&'a [u8], bool) {
    match bound {
        Bound::Included(key) => (key, false),
        Bound::Excluded(key) => (key, true),
        Bound::Unbounded => (open, false),
    }
}

macro_rules! range_query {
    ($order:literal) => {
        concat!(
            "SELECT k,v FROM kv WHERE k BETWEEN ?1 AND ?2 AND k <> ?3 ",
            "AND (?4 OR k <> ?1) AND (?5 OR k <> ?2) ORDER BY ",
            $order,
            " LIMIT ?6",
        )
    };
}

const RANGE_SQL: [&str; 2] = [range_query!("k ASC"), range_query!("k DESC")];

type Visitor<'a> = dyn FnMut(&[u8], &[u8]) -> bool + 'a;

fn visit_rows(
    db: &Connection,
    sql: &str,
    lo: (&[u8], bool),
    hi: (&[u8], bool),
    limit: i64,
    visit: &mut Visitor<'_>,
) -> Result<(), Refusal> {
    let mut stmt = db.prepare_cached(sql).refusal()?;
    let args = params![lo.0, hi.0, EPOCH_KEY, !lo.1, !hi.1, limit];
    let mut rows = stmt.query(args).refusal()?;
    while let Some(row) = rows.next().refusal()? {
        if !visit(blob(row, 0)?, blob(row, 1)?) {
            break;
        }
    }
    Ok(())
}

fn blob<'a>(row: &'a Row<'_>, column: usize) -> Result<&'a [u8], Refusal> {
    row.get_ref(column)
        .refusal()?
        .as_blob()
        .map_err(|_| damaged("store row is not a blob"))
}

fn read(db: &Connection, key: &[u8]) -> Result<Option<Value>, Refusal> {
    let mut get = db.prepare_cached(GET).refusal()?;
    get.query_row([key], |row| row.get(0)).optional().refusal()
}

fn read_many(db: &Connection, keys: &[&[u8]]) -> Result<Vec<Option<Value>>, Refusal> {
    let mut get = db.prepare_cached(GET).refusal()?;
    keys.iter()
        .map(|key| get.query_row([key], |row| row.get(0)).optional().refusal())
        .collect()
}

fn read_epoch(db: &Connection) -> Result<(Epoch, u8), Refusal> {
    match read(db, EPOCH_KEY)?.as_deref() {
        Some([a, b, c, d, e, f, g, h, stamp @ (0 | 1)]) => Ok((
            Epoch::from_be_bytes([*a, *b, *c, *d, *e, *f, *g, *h]),
            *stamp,
        )),
        _ => Err(damaged("writer epoch is missing or damaged")),
    }
}

fn write_epoch(db: &Connection, epoch: Epoch, stamp: u8) -> Result<(), Refusal> {
    let mut value = [0; 9];
    value[..8].copy_from_slice(&epoch.to_be_bytes());
    // A strict commit must produce a WAL frame even if the batch changes no user key.
    value[8] = stamp ^ 1;
    let mut put = db.prepare_cached(PUT).refusal()?;
    put.execute(params![EPOCH_KEY, value]).refusal().map(|_| ())
}

fn scalar<T: rusqlite::types::FromSql>(db: &Connection, sql: &str) -> Result<T, Refusal> {
    db.prepare_cached(sql)
        .refusal()?
        .query_row([], |row| row.get(0))
        .refusal()
}

fn synchronous(db: &Connection, durability: Durability) -> Result<(), Refusal> {
    let mode = match durability {
        Durability::Strict => "FULL",
        Durability::Relaxed => "NORMAL",
    };
    db.pragma_update(None, "synchronous", mode).refusal()
}

trait Checked<T> {
    fn refusal(self) -> Result<T, Refusal>;
}

impl<T> Checked<T> for rusqlite::Result<T> {
    fn refusal(self) -> Result<T, Refusal> {
        self.map_err(sqlite_refusal)
    }
}

fn damaged(reason: &str) -> Refusal {
    Refusal::CannotRecover(reason.into())
}

fn immediate(db: &mut Connection) -> Result<rusqlite::Transaction<'_>, Refusal> {
    use TransactionBehavior::Immediate;
    db.transaction_with_behavior(Immediate).refusal()
}

fn sqlite_refusal(error: rusqlite::Error) -> Refusal {
    use ErrorCode::*;
    match error.sqlite_error_code() {
        Some(DiskFull) => Refusal::Full,
        Some(DatabaseBusy | DatabaseLocked | OperationInterrupted) => Refusal::Busy,
        Some(SystemIoFailure | CannotOpen | PermissionDenied | ReadOnly) => {
            Refusal::HostFailure(error.to_string())
        }
        _ => Refusal::CannotRecover(error.to_string()),
    }
}

fn io_refusal(error: io::Error) -> Refusal {
    match error.kind() {
        io::ErrorKind::QuotaExceeded | io::ErrorKind::StorageFull => Refusal::Full,
        io::ErrorKind::WouldBlock => Refusal::Busy,
        _ => Refusal::HostFailure(error.to_string()),
    }
}

#[cfg(test)]
#[path = "native_tests.rs"]
mod tests;
