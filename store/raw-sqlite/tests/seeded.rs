//! Seeded W1 tests for opt-in `exact-raw-sqlite` (LLP 1198 D2).

use exact_raw_sqlite::{reserve, Command, Database, ForeignKeys, RawSqliteError, Refused};

fn open(dir: &tempfile::TempDir) -> Database {
    let path = dir.path().canonicalize().unwrap().join("app.db");
    Database::open(path).unwrap()
}

#[test]
fn seeded_authorizer_refuses_escapes_and_manual_transactions() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(&dir);
    for sql in [
        "ATTACH DATABASE '/tmp/escape.db' AS escaped",
        "DETACH main",
        "VACUUM INTO '/tmp/escape.db'",
        "PRAGMA temp_store_directory='/tmp'",
        "PRAGMA writable_schema=ON",
        "PRAGMA journal_mode=OFF",
        "SELECT load_extension('/tmp/evil.so')",
        "CREATE VIRTUAL TABLE x USING fts5(body)",
        "BEGIN",
        "COMMIT",
        "SAVEPOINT x",
        "ROLLBACK",
    ] {
        let res = db.prepare(sql).and_then(|_| db.execute(sql, &[]));
        assert!(
            matches!(res, Err(RawSqliteError::Unauthorized(_))),
            "{sql} should be Unauthorized, got {res:?}"
        );
    }
    assert!(db.execute("PRAGMA user_version=3", &[]).is_ok());
    assert!(db.prepare("SELECT 1; SELECT 2").is_err());
    assert!(db.execute("SELECT 1", &[]).is_err());
    assert!(db.query("CREATE TABLE bad(id)", &[]).is_err());
}

#[test]
fn seeded_foreign_keys_check_rolls_back_violations_and_restores_enforcement() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(&dir);
    db.execute("CREATE TABLE parents(id INTEGER PRIMARY KEY)", &[])
        .unwrap();
    db.execute(
        "CREATE TABLE children(id INTEGER PRIMARY KEY, pid INTEGER REFERENCES parents(id))",
        &[],
    )
    .unwrap();
    db.execute("INSERT INTO parents VALUES (1)", &[]).unwrap();
    db.execute("INSERT INTO children VALUES (10, 1)", &[])
        .unwrap();

    // Deleting referenced parent under ForeignKeys::Check must fail and roll back cleanly.
    let err = db
        .transaction_with(
            &[Command {
                sql: "DELETE FROM parents WHERE id = 1".into(),
                params: vec![],
            }],
            ForeignKeys::Check,
        )
        .unwrap_err();
    assert!(err.to_string().contains("foreign-key violation"), "{err}");
    // Foreign keys must still be enforced after rollback.
    assert!(db
        .execute("INSERT INTO children VALUES (11, 999)", &[])
        .is_err());
}

#[test]
fn seeded_per_inode_reservation_blocks_concurrent_sqlite_libraries() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("shared.db");
    let guard = reserve(&path).unwrap();
    assert!(!guard.existed());
    assert!(matches!(
        Database::open(&path),
        Err(RawSqliteError::Reserved(_))
    ));
    drop(guard);

    let db = Database::open(&path).unwrap();
    assert_eq!(reserve(&path).unwrap_err(), Refused::Open);
    db.close().unwrap();
    let guard2 = reserve(&path).unwrap();
    assert!(guard2.existed());
}

#[cfg(unix)]
#[test]
fn seeded_symlink_database_and_parent_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), root.join("linked")).unwrap();
    assert!(Database::open(root.join("linked/app.db")).is_err());
    std::os::unix::fs::symlink(outside.path().join("outside.db"), root.join("app.db")).unwrap();
    assert!(Database::open(root.join("app.db")).is_err());
    assert!(!outside.path().join("outside.db").exists());
}
