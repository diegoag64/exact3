use rusqlite::types::ValueRef;
use rusqlite::{params, Connection, OptionalExtension, Transaction};

use super::search::INDEX_MAX_LOCAL;
use super::Key;

pub(super) const CREATE: &str =
    "CREATE TABLE kv (k BLOB PRIMARY KEY, v BLOB NOT NULL) WITHOUT ROWID;
CREATE TABLE bodies (id INTEGER PRIMARY KEY, v BLOB NOT NULL)";
pub(super) const PROJECT_VALUE: &str =
    "CASE WHEN typeof(kv.v)='integer' THEN bodies.v ELSE kv.v END";
pub(super) const JOIN: &str =
    " FROM kv LEFT JOIN bodies ON bodies.id = CASE WHEN typeof(kv.v)='integer' THEN kv.v END";
pub(super) const KEY_GET: &str = "SELECT v FROM kv WHERE k = ?1";
pub(super) const BODY_GET: &str = "SELECT v FROM bodies WHERE id = ?1";
const OLD_ID: &str = "SELECT CASE WHEN typeof(v)='integer' THEN v END FROM kv WHERE k = ?1";
const BODY_INSERT: &str = "INSERT INTO bodies (v) VALUES (?1)";
const BODY_UPDATE: &str = "UPDATE bodies SET v = ?2 WHERE id = ?1";
const BODY_DELETE: &str = "DELETE FROM bodies WHERE id = ?1";
const SET_REF: &str = "INSERT OR REPLACE INTO kv (k,v) VALUES (?1,?2)";

const TYPICAL_RECORD_HEADER: usize = 4;
const TYPICAL_INLINE_LIMIT: usize = INDEX_MAX_LOCAL - size_of::<Key>() - TYPICAL_RECORD_HEADER;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Threshold {
    Zero,
    Typical,
}

impl Threshold {
    pub(super) fn bytes(self) -> usize {
        match self {
            Self::Zero => 0,
            Self::Typical => TYPICAL_INLINE_LIMIT,
        }
    }
}

pub(super) fn joined_get() -> String {
    format!("SELECT {PROJECT_VALUE}{JOIN} WHERE k = ?1")
}

pub(super) fn read(db: &Connection, key: &[u8]) -> Option<Vec<u8>> {
    let mut statement = db.prepare_cached(KEY_GET).unwrap();
    let mut cursor = statement.query([key]).unwrap();
    let row = cursor.next().unwrap()?;
    Some(match row.get_ref(0).unwrap() {
        ValueRef::Blob(inline) => inline.to_vec(),
        // The live key cursor pins the snapshot until the body statement ends.
        ValueRef::Integer(id) => db
            .prepare_cached(BODY_GET)
            .unwrap()
            .query_row([id], |row| row.get(0))
            .unwrap(),
        cell => panic!("unexpected key cell {cell:?}"),
    })
}

pub(super) fn old_id(db: &Connection, key: &[u8]) -> Option<i64> {
    db.prepare_cached(OLD_ID)
        .unwrap()
        .query_row([key], |row| row.get(0))
        .optional()
        .unwrap()
        .flatten()
}

pub(super) fn put(
    tx: &Transaction<'_>,
    key: &[u8],
    value: &[u8],
    threshold: Threshold,
    replace_body: bool,
) {
    let old = old_id(tx, key);
    let mut set = tx.prepare_cached(SET_REF).unwrap();
    if value.len() <= threshold.bytes() {
        set.execute(params![key, value]).unwrap();
    } else if let Some(id) = old.filter(|_| !replace_body) {
        assert_eq!(
            tx.prepare_cached(BODY_UPDATE)
                .unwrap()
                .execute(params![id, value])
                .unwrap(),
            1
        );
        return;
    } else {
        tx.prepare_cached(BODY_INSERT)
            .unwrap()
            .execute([value])
            .unwrap();
        set.execute(params![key, tx.last_insert_rowid()]).unwrap();
    }
    remove_body(tx, old);
}

pub(super) fn delete(tx: &Transaction<'_>, key: &Key, delete_key: &mut rusqlite::Statement<'_>) {
    let old = old_id(tx, key);
    assert_eq!(delete_key.execute([key]).unwrap(), 1);
    remove_body(tx, old);
}

fn remove_body(tx: &Transaction<'_>, old: Option<i64>) {
    if let Some(id) = old {
        assert_eq!(
            tx.prepare_cached(BODY_DELETE)
                .unwrap()
                .execute([id])
                .unwrap(),
            1
        );
    }
}

pub(super) fn check_links(db: &Connection, expected: i64) {
    let (bodies, linked, distinct): (i64, i64, i64) = db
        .query_row(
            &format!("SELECT (SELECT count(*) FROM bodies), count(bodies.id), count(DISTINCT bodies.id){JOIN}"),
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    let refs: i64 = db
        .query_row(
            "SELECT count(*) FROM kv WHERE typeof(v)='integer'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        (bodies, linked, distinct, refs),
        (expected, expected, expected, expected)
    );
}
