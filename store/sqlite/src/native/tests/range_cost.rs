#![cfg(debug_assertions)]

use super::*;
use rusqlite::StatementStatus::{Sort, VmStep};
use std::sync::atomic::Ordering;
use std::time::Instant;

// Included bounds take ten key-cursor steps per row, plus one seek and exit.
const FIXED: i32 = 24;
const KEY_STEPS: i32 = 10;
const BODY_STEPS: i32 = 10;
macro_rules! scalar_range {
    ($order:literal) => {
        range_query!(
            $order,
            "CASE WHEN typeof(kv.v)='integer' THEN
            (SELECT v FROM bodies WHERE id=kv.v) ELSE kv.v END"
        )
    };
}
const SCALAR: [&str; 2] = [scalar_range!("k ASC"), scalar_range!("k DESC")];

fn steps(db: &Connection, sql: &str) -> i32 {
    let stmt = db.prepare_cached(sql).unwrap();
    let steps = stmt.get_status(VmStep);
    stmt.reset_status(VmStep);
    assert_eq!(stmt.get_status(Sort), 0);
    steps
}

#[test]
fn seeded_range_cost_refuses_per_row_scalar_work() {
    for (retained, delivered) in [(128_u32, 32_u32), (1024, 256)] {
        for mixed in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let mut store = SqliteDirectory::open_exclusive(temp.path(), 1).unwrap();
            for start in (0..retained).step_by(128) {
                let batch = Batch::new((start..start + 128).map(|id| {
                    let length = if mixed && id % 2 == 0 { 2048 } else { 100 };
                    Operation::Put(id.to_be_bytes().to_vec(), vec![id as u8; length])
                }))
                .unwrap();
                assert!(!store.maintain().unwrap());
                store.commit(&batch, Durability::Relaxed).unwrap();
            }
            let [statements, _] = statement_counts(&mut store.db);
            let lo = 1_u32.to_be_bytes();
            let hi = delivered.to_be_bytes();
            for reverse in [false, true] {
                let range = Range {
                    lo: Bound::Included(&lo),
                    hi: Bound::Included(&hi),
                    limit: delivered as usize,
                    reverse,
                };
                let index = usize::from(reverse);
                for seeded in [false, true] {
                    let sql = if seeded {
                        SCALAR[index]
                    } else {
                        RANGE_SQL[index]
                    };
                    let mut seen = 0;
                    let mut refs = 0;
                    let mut visit = |key: &[u8], value: &[u8]| {
                        let id = if reverse { delivered - seen } else { seen + 1 };
                        assert_eq!(key, id.to_be_bytes());
                        let side = mixed && id % 2 == 0;
                        assert_eq!(value.len(), if side { 2048 } else { 100 });
                        assert_eq!(value[0], id as u8);
                        seen += 1;
                        refs += i32::from(side);
                        true
                    };
                    statements.store(0, Ordering::Relaxed);
                    let started = Instant::now();
                    if seeded {
                        visit_rows(&store.db, sql, range, &mut visit).unwrap();
                    } else {
                        store.range(range, &mut visit).unwrap();
                    }
                    let elapsed = started.elapsed();
                    let count = statements.load(Ordering::Relaxed);
                    let keys = steps(&store.db, sql);
                    let bodies = steps(&store.db, BODY_GET);
                    let key_bound = FIXED + KEY_STEPS * delivered as i32;
                    assert_eq!(seen, delivered);
                    assert_eq!(refs, if mixed { delivered as i32 / 2 } else { 0 });
                    if seeded {
                        assert!(
                            keys > key_bound,
                            "scalar seed used {keys} steps, bound {key_bound}"
                        );
                    } else {
                        assert!(
                            keys <= key_bound,
                            "key cursor used {keys} steps, bound {key_bound}"
                        );
                        assert!(
                            bodies <= BODY_STEPS * refs,
                            "body cursors used {bodies} steps"
                        );
                        assert_eq!(count, 1 + refs as usize);
                    }
                    println!("{retained} retained, {seen} visited, {refs} referenced, reverse={reverse}, seed={seeded}: {count} statements, {keys} key steps, {bodies} body steps, {elapsed:?}");
                }
            }
        }
    }
}
