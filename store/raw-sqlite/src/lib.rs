//! Opt-in raw app-facing SQLite crate directly over `rusqlite` (LLP 1198 D2).
//!
//! Distinct from `store/sqlite/` (`LLP 1172.026.004`'s private KV byte store) and never
//! linked into `js/runtime/` by default. Enforces symlink refusal, per-inode mutual
//! exclusion (`held.rs`), a strict SQL authorizer (blocking `ATTACH`, `DETACH`,
//! `load_extension`, virtual tables, disallowed `PRAGMA`s, and manual transaction verbs),
//! bounded results (16 MiB / 100,000 rows), and atomic `ForeignKeys::Check` migrations.

mod held;
pub use held::{reserve, Refused, Reservation};

use rusqlite::{
    config::DbConfig,
    fallible_iterator::FallibleIterator,
    hooks::{AuthAction, AuthContext, Authorization},
    limits::Limit,
    types::{Value as SqlValue, ValueRef},
    Batch, Connection as RusqliteConnection, OpenFlags, Transaction, TransactionBehavior,
};
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, OnceLock,
};

pub const MAX_RESULT_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_ROWS: usize = 100_000;
pub const MAX_COMMANDS: usize = 10_000;

const BUSY: &str = "SQLite EBUSY: ";
const PRAGMAS: [&str; 10] = [
    "user_version",
    "application_id",
    "table_info",
    "table_xinfo",
    "index_list",
    "index_info",
    "foreign_key_list",
    "foreign_key_check",
    "integrity_check",
    "quick_check",
];
const FOREIGN_KEYS_CHECK: &str = "to rebuild a table other rows reference, run the batch as transaction(statements, { foreignKeys: \"check\" })";

/// Typed error surface for raw SQLite operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RawSqliteError {
    InvalidArgument(String),
    Busy(String),
    Unauthorized(String),
    Reserved(String),
    Failed(String),
}

impl fmt::Display for RawSqliteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArgument(m) => f.write_str(m),
            Self::Busy(m) => write!(f, "{BUSY}{m}"),
            Self::Unauthorized(m) => write!(f, "SQLite: not authorized: {m}"),
            Self::Reserved(m) | Self::Failed(m) => write!(f, "SQLite: {m}"),
        }
    }
}

impl std::error::Error for RawSqliteError {}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rows {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecuteResult {
    pub changes: u64,
    pub last_insert_rowid: i64,
}

#[derive(Debug, Clone)]
pub struct Command {
    pub sql: String,
    pub params: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatementInfo {
    pub parameter_count: usize,
    pub columns: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForeignKeys {
    Enforce,
    Check,
}

pub struct Location {
    pub path: PathBuf,
}

/// Optional pay-for-use provider trait injected by app shells or sessions.
pub trait Provider: Send + Sync {
    fn open(&self, location: Location) -> Result<Database, RawSqliteError>;
}

#[derive(Default)]
pub struct SqliteProvider;

impl Provider for SqliteProvider {
    fn open(&self, location: Location) -> Result<Database, RawSqliteError> {
        Database::open(location.path)
    }
}

static LINKED: OnceLock<Arc<dyn Provider>> = OnceLock::new();

/// Register raw SQLite when a generated app shell links `sqlite` by composition.
pub fn link() {
    let _ = LINKED.set(Arc::new(SqliteProvider));
}

/// Linked provider when registered by an app shell; `None` when SQLite is not linked.
pub fn linked() -> Option<Arc<dyn Provider>> {
    LINKED.get().cloned()
}

thread_local! {
    static REFUSED: std::cell::Cell<Option<String>> = const { std::cell::Cell::new(None) };
}

fn sql_error(e: rusqlite::Error) -> RawSqliteError {
    use rusqlite::ErrorCode::{DatabaseBusy, DatabaseLocked};
    let message = match &e {
        rusqlite::Error::SqlInputError { msg, .. } => msg.clone(),
        e => e.to_string(),
    };
    match (REFUSED.take(), e.sqlite_error_code()) {
        (Some(why), _) => RawSqliteError::Unauthorized(why),
        (None, Some(DatabaseBusy | DatabaseLocked)) => RawSqliteError::Busy(message),
        (None, _) if message.eq_ignore_ascii_case("no such function: load_extension") => {
            RawSqliteError::Unauthorized("load_extension: extensions are not loaded".into())
        }
        (None, _) => RawSqliteError::Failed(message),
    }
}

fn validate_path(path: &Path) -> Result<(), RawSqliteError> {
    if !path.is_absolute()
        || path.to_str().is_none()
        || path.as_os_str().as_encoded_bytes().contains(&0)
    {
        return Err(RawSqliteError::InvalidArgument(
            "SQLite requires an absolute native filename".into(),
        ));
    }
    let mut ancestor = PathBuf::new();
    for part in path.components() {
        if matches!(part, Component::ParentDir) {
            return Err(RawSqliteError::Failed(
                "parent traversal is not allowed".into(),
            ));
        }
        ancestor.push(part);
        match std::fs::symlink_metadata(&ancestor) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(RawSqliteError::Failed(
                    "symbolic links are not allowed".into(),
                ));
            }
            Ok(meta) if ancestor == path && !meta.is_file() => {
                return Err(RawSqliteError::Failed(
                    "database must be a regular file".into(),
                ));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && ancestor == path => {}
            Err(e) => return Err(RawSqliteError::Failed(e.to_string())),
        }
    }
    Ok(())
}

struct Session {
    connection: Mutex<Option<RusqliteConnection>>,
    internal_transaction: Arc<AtomicBool>,
    checking: Arc<AtomicBool>,
    // Dropped after `connection` so the file descriptor closes before releasing the guard.
    held: held::Count,
}

/// Owned handle to a guarded raw SQLite database connection.
#[derive(Clone)]
pub struct Database {
    session: Arc<Session>,
}

impl Database {
    /// Open a database file directly (preferred over process-global `linked()`).
    pub fn open(path: impl AsRef<Path>) -> Result<Self, RawSqliteError> {
        let path = path.as_ref();
        validate_path(path)?;
        let held = held::open(path).map_err(|refused| match refused {
            held::Refused::Create(why) => RawSqliteError::Failed(why),
            _ => RawSqliteError::Reserved(format!(
                "{} is reserved for another SQLite library in this process until released",
                path.display()
            )),
        })?;
        REFUSED.take();
        let mut conn = RusqliteConnection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(sql_error)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(sql_error)?;
        conn.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)
            .map_err(sql_error)?;
        conn.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)
            .map_err(sql_error)?;
        conn.execute_batch("PRAGMA foreign_keys=ON; PRAGMA temp_store=MEMORY;")
            .map_err(sql_error)?;
        conn.set_limit(Limit::SQLITE_LIMIT_LENGTH, MAX_RESULT_BYTES as i32)
            .map_err(sql_error)?;
        conn.set_limit(Limit::SQLITE_LIMIT_SQL_LENGTH, 1024 * 1024)
            .map_err(sql_error)?;
        conn.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)
            .map_err(sql_error)?;

        let internal_transaction = Arc::new(AtomicBool::new(false));
        let internal = Arc::clone(&internal_transaction);
        let checking = Arc::new(AtomicBool::new(false));
        let checked = Arc::clone(&checking);
        conn.authorizer(Some(move |ctx: AuthContext<'_>| {
            let refused = match ctx.action {
                AuthAction::Attach { .. } | AuthAction::Detach { .. } => {
                    "ATTACH and DETACH: a connection reaches only its own file".into()
                }
                AuthAction::CreateVtable { .. } | AuthAction::DropVtable { .. } => {
                    "a virtual table: no virtual table modules are loaded".into()
                }
                AuthAction::Savepoint { .. } => {
                    "SAVEPOINT: use transaction([...]) for statements that commit together".into()
                }
                AuthAction::Transaction { .. } if !internal.load(Ordering::Relaxed) => {
                    "BEGIN, COMMIT and ROLLBACK: use transaction([...]) for statements that commit together".into()
                }
                AuthAction::Function { function_name }
                    if function_name.eq_ignore_ascii_case("load_extension") =>
                {
                    "load_extension: extensions are not loaded".into()
                }
                AuthAction::Pragma { pragma_name, .. }
                    if pragma_name.eq_ignore_ascii_case("foreign_keys") =>
                {
                    if checked.load(Ordering::Relaxed) {
                        return Authorization::Ignore;
                    }
                    format!(
                        "PRAGMA {pragma_name}: the host sets the connection's options; app SQL may run only PRAGMA {}; {FOREIGN_KEYS_CHECK}",
                        PRAGMAS.join(", ")
                    )
                }
                AuthAction::Pragma { pragma_name, .. }
                    if !PRAGMAS.contains(&pragma_name.to_ascii_lowercase().as_str()) =>
                {
                    format!(
                        "PRAGMA {pragma_name}: the host sets the connection's options; app SQL may run only PRAGMA {}",
                        PRAGMAS.join(", ")
                    )
                }
                AuthAction::Unknown { code, .. } => format!("an operation SQLite names {code}"),
                _ => return Authorization::Allow,
            };
            REFUSED.set(Some(refused));
            Authorization::Deny
        }))
        .map_err(|e| RawSqliteError::Failed(e.to_string()))?;

        Ok(Self {
            session: Arc::new(Session {
                connection: Mutex::new(Some(conn)),
                internal_transaction,
                checking,
                held,
            }),
        })
    }

    pub fn prepare(&self, sql: &str) -> Result<Statement, RawSqliteError> {
        let info = self.with(|conn| validate(conn, sql))?;
        Ok(Statement {
            database: self.clone(),
            sql: sql.into(),
            info,
            closed: AtomicBool::new(false),
        })
    }

    pub fn execute(&self, sql: &str, params: &[Value]) -> Result<ExecuteResult, RawSqliteError> {
        self.with(|conn| execute_on(conn, sql, params))
    }

    pub fn query(&self, sql: &str, params: &[Value]) -> Result<Rows, RawSqliteError> {
        self.with(|conn| {
            validate(conn, sql)?;
            let mut stmt = conn.prepare_cached(sql).map_err(sql_error)?;
            if !stmt.readonly() {
                return Err(RawSqliteError::Failed(
                    "query requires a read-only statement".into(),
                ));
            }
            let columns: Vec<String> = stmt.column_names().map(str::to_string).collect();
            let mut budget = columns.iter().map(String::len).sum::<usize>();
            let mut cursor = stmt
                .query(rusqlite::params_from_iter(parameters(params)?))
                .map_err(sql_error)?;
            let mut rows = Vec::new();
            while let Some(row) = cursor.next().map_err(sql_error)? {
                if rows.len() == MAX_ROWS {
                    return Err(RawSqliteError::Failed(
                        "query result exceeds row limit".into(),
                    ));
                }
                let mut values = Vec::with_capacity(columns.len());
                for i in 0..columns.len() {
                    let v = row
                        .get_ref(i)
                        .map_err(|e| RawSqliteError::Failed(e.to_string()))?;
                    budget = budget.saturating_add(
                        std::mem::size_of::<Value>()
                            + match v {
                                ValueRef::Text(b) | ValueRef::Blob(b) => b.len(),
                                _ => 0,
                            },
                    );
                    if budget > MAX_RESULT_BYTES {
                        return Err(RawSqliteError::Failed(
                            "query result exceeds 16 MiB limit".into(),
                        ));
                    }
                    values.push(match v {
                        ValueRef::Null => Value::Null,
                        ValueRef::Integer(n) => Value::Integer(n),
                        ValueRef::Real(n) => Value::Real(n),
                        ValueRef::Text(b) => Value::Text(
                            std::str::from_utf8(b)
                                .map_err(|e| RawSqliteError::Failed(e.to_string()))?
                                .to_string(),
                        ),
                        ValueRef::Blob(b) => Value::Blob(b.to_vec()),
                    });
                }
                rows.push(values);
            }
            Ok(Rows { columns, rows })
        })
    }

    pub fn transaction(&self, commands: &[Command]) -> Result<Vec<ExecuteResult>, RawSqliteError> {
        self.transaction_with(commands, ForeignKeys::Enforce)
    }

    pub fn transaction_with(
        &self,
        commands: &[Command],
        foreign_keys: ForeignKeys,
    ) -> Result<Vec<ExecuteResult>, RawSqliteError> {
        if commands.len() > MAX_COMMANDS {
            return Err(RawSqliteError::Failed(
                "transaction exceeds 10000 commands".into(),
            ));
        }
        let mut guard = self
            .session
            .connection
            .lock()
            .map_err(|_| RawSqliteError::Failed("connection lock poisoned".into()))?;
        let conn = guard
            .as_ref()
            .ok_or_else(|| RawSqliteError::Failed("database is closed".into()))?;
        REFUSED.take();
        if foreign_keys == ForeignKeys::Enforce {
            return self.batch(conn, commands, false);
        }
        conn.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_FKEY, false)
            .map_err(sql_error)?;
        let restore = RestoreFkey {
            conn,
            checking: &self.session.checking,
        };
        let outcome = self.batch(conn, commands, true);
        drop(restore);
        if !matches!(
            conn.db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_FKEY),
            Ok(true)
        ) {
            *guard = None;
            return Err(RawSqliteError::Failed(
                "foreign keys could not be turned back on, so the database is closed".into(),
            ));
        }
        outcome
    }

    pub fn close(&self) -> Result<(), RawSqliteError> {
        let mut guard = self
            .session
            .connection
            .lock()
            .map_err(|_| RawSqliteError::Failed("connection lock poisoned".into()))?;
        if let Some(conn) = guard.take() {
            if let Err((conn, e)) = conn.close() {
                *guard = Some(conn);
                return Err(RawSqliteError::Failed(e.to_string()));
            }
        }
        self.session.held.release();
        Ok(())
    }

    fn with<T>(
        &self,
        f: impl FnOnce(&RusqliteConnection) -> Result<T, RawSqliteError>,
    ) -> Result<T, RawSqliteError> {
        let guard = self
            .session
            .connection
            .lock()
            .map_err(|_| RawSqliteError::Failed("connection lock poisoned".into()))?;
        f(guard
            .as_ref()
            .ok_or_else(|| RawSqliteError::Failed("database is closed".into()))?)
    }

    fn batch(
        &self,
        conn: &RusqliteConnection,
        commands: &[Command],
        check: bool,
    ) -> Result<Vec<ExecuteResult>, RawSqliteError> {
        self.session
            .internal_transaction
            .store(true, Ordering::Relaxed);
        let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate);
        self.session
            .internal_transaction
            .store(false, Ordering::Relaxed);
        let tx = tx.map_err(sql_error)?;
        self.session.checking.store(check, Ordering::Relaxed);
        let results: Result<Vec<_>, _> = commands
            .iter()
            .enumerate()
            .map(|(i, cmd)| {
                execute_on(&tx, &cmd.sql, &cmd.params).map_err(|e| {
                    let at = format!("statement {} of {}", i + 1, commands.len());
                    in_statement(e, &at, &cmd.sql)
                })
            })
            .collect();
        self.session.checking.store(false, Ordering::Relaxed);
        let results = results.and_then(|vals| {
            if check {
                check_foreign_keys(&tx).map(|()| vals)
            } else {
                Ok(vals)
            }
        });
        self.session
            .internal_transaction
            .store(true, Ordering::Relaxed);
        let outcome = match results {
            Ok(vals) => tx.commit().map(|()| vals).map_err(sql_error),
            Err(e) => {
                drop(tx);
                Err(e)
            }
        };
        self.session
            .internal_transaction
            .store(false, Ordering::Relaxed);
        outcome
    }
}

pub struct Statement {
    database: Database,
    sql: String,
    pub info: StatementInfo,
    closed: AtomicBool,
}

impl Statement {
    fn check(&self) -> Result<(), RawSqliteError> {
        if self.closed.load(Ordering::Acquire) {
            Err(RawSqliteError::Failed("SQLite statement is closed".into()))
        } else {
            Ok(())
        }
    }

    pub fn execute(&self, params: &[Value]) -> Result<ExecuteResult, RawSqliteError> {
        self.check()?;
        self.database.execute(&self.sql, params)
    }

    pub fn query(&self, params: &[Value]) -> Result<Rows, RawSqliteError> {
        self.check()?;
        self.database.query(&self.sql, params)
    }

    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
    }
}

struct RestoreFkey<'a> {
    conn: &'a RusqliteConnection,
    checking: &'a AtomicBool,
}

impl Drop for RestoreFkey<'_> {
    fn drop(&mut self) {
        self.checking.store(false, Ordering::Relaxed);
        let _ = self
            .conn
            .set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_FKEY, true);
    }
}

fn validate(conn: &RusqliteConnection, sql: &str) -> Result<StatementInfo, RawSqliteError> {
    REFUSED.take();
    let mut batch = Batch::new(conn, sql);
    let stmt = batch
        .next()
        .map_err(sql_error)?
        .ok_or_else(|| RawSqliteError::Failed("expected one SQL statement".into()))?;
    let info = StatementInfo {
        parameter_count: stmt.parameter_count(),
        columns: stmt.column_names().map(str::to_string).collect(),
    };
    if batch.next().map_err(sql_error)?.is_some() {
        return Err(RawSqliteError::Failed("expected one SQL statement".into()));
    }
    Ok(info)
}

fn parameters(params: &[Value]) -> Result<Vec<SqlValue>, RawSqliteError> {
    let bytes = params.iter().try_fold(0usize, |size, v| {
        size.checked_add(std::mem::size_of::<Value>())?
            .checked_add(match v {
                Value::Text(s) => s.len(),
                Value::Blob(b) => b.len(),
                _ => 0,
            })
    });
    if bytes.is_none_or(|b| b > MAX_RESULT_BYTES) {
        return Err(RawSqliteError::Failed(
            "parameters exceed 16 MiB limit".into(),
        ));
    }
    params
        .iter()
        .map(|v| match v {
            Value::Null => Ok(SqlValue::Null),
            Value::Integer(n) => Ok(SqlValue::Integer(*n)),
            Value::Real(n) if n.is_finite() => Ok(SqlValue::Real(*n)),
            Value::Real(_) => Err(RawSqliteError::InvalidArgument(
                "SQLite real must be finite".into(),
            )),
            Value::Text(s) => Ok(SqlValue::Text(s.clone())),
            Value::Blob(b) => Ok(SqlValue::Blob(b.clone())),
        })
        .collect()
}

fn execute_on(
    conn: &RusqliteConnection,
    sql: &str,
    params: &[Value],
) -> Result<ExecuteResult, RawSqliteError> {
    validate(conn, sql)?;
    let mut stmt = conn.prepare_cached(sql).map_err(sql_error)?;
    if stmt.column_count() != 0 {
        return Err(RawSqliteError::Failed(
            "execute does not accept a statement returning rows; use query".into(),
        ));
    }
    let changes = stmt
        .execute(rusqlite::params_from_iter(parameters(params)?))
        .map_err(sql_error)?;
    Ok(ExecuteResult {
        changes: changes as u64,
        last_insert_rowid: conn.last_insert_rowid(),
    })
}

fn in_statement(e: RawSqliteError, at: &str, sql: &str) -> RawSqliteError {
    const SHOWN: usize = 200;
    let sql = sql.trim();
    let short = match sql.char_indices().nth(SHOWN) {
        Some((end, _)) => format!("{}…", &sql[..end]),
        None => sql.to_string(),
    };
    match e {
        RawSqliteError::Busy(m) => RawSqliteError::Busy(format!("{at} ({short}): {m}")),
        RawSqliteError::Unauthorized(m) => {
            RawSqliteError::Unauthorized(format!("{at} ({short}): {m}"))
        }
        RawSqliteError::InvalidArgument(m) => {
            RawSqliteError::InvalidArgument(format!("{at} ({short}): {m}"))
        }
        RawSqliteError::Reserved(m) => RawSqliteError::Reserved(format!("{at} ({short}): {m}")),
        RawSqliteError::Failed(m) => RawSqliteError::Failed(format!("{at} ({short}): {m}")),
    }
}

fn check_foreign_keys(conn: &RusqliteConnection) -> Result<(), RawSqliteError> {
    const FAILED: &str = "foreign key check failed, the batch is rolled back";
    let mut count = 0usize;
    let mut named: Vec<(String, Option<i64>, String)> = Vec::with_capacity(4);
    for schema in ["main", "temp"] {
        let mut stmt = conn
            .prepare(&format!("PRAGMA {schema}.foreign_key_check"))
            .map_err(sql_error)?;
        let mut rows = stmt.query([]).map_err(sql_error)?;
        while let Some(row) = rows.next().map_err(sql_error)? {
            count += 1;
            let rowid: Option<i64> = row.get(1).map_err(sql_error)?;
            let table = row
                .get_ref(0)
                .map_err(sql_error)?
                .as_str()
                .map_err(|e| RawSqliteError::Failed(e.to_string()))?;
            let parent = row
                .get_ref(2)
                .map_err(sql_error)?
                .as_str()
                .map_err(|e| RawSqliteError::Failed(e.to_string()))?;
            if named.len() == 3
                && (table, rowid, parent) >= (named[2].0.as_str(), named[2].1, named[2].2.as_str())
            {
                continue;
            }
            named.push((table.to_string(), rowid, parent.to_string()));
            named.sort();
            named.truncate(3);
        }
    }
    if count == 0 {
        return Ok(());
    }
    let desc: Vec<String> = named
        .iter()
        .map(|(t, id, p)| match id {
            Some(id) => format!("{t} row {id} (references {p})"),
            None => format!("a {t} row (references {p})"),
        })
        .collect();
    let more = if count > 3 {
        format!(", and {} more", count - 3)
    } else {
        String::new()
    };
    Err(RawSqliteError::Failed(if count == 1 {
        format!("{FAILED}: 1 foreign-key violation: {}", desc[0])
    } else {
        format!(
            "{FAILED}: {count} foreign-key violations: {}{more}",
            desc.join(", ")
        )
    }))
}
