use super::*;
use exact_store_api::Operation;

fn put(key: u8, value: Vec<u8>) -> Operation {
    Operation::Put(vec![key], value)
}

#[test]
fn seeded_foreign_and_future_formats_are_refused() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let path = dir.join(FILE);
    let unrelated = Connection::open(&path).unwrap();
    scalar::<String>(&unrelated, "PRAGMA journal_mode=WAL").unwrap();
    unrelated
        .execute_batch("CREATE TABLE other (data TEXT)")
        .unwrap();
    unrelated.close().unwrap();
    let foreign = fs::read(&path).unwrap();
    for bytes in [&[][..], b"unrecognized file", &foreign] {
        fs::write(&path, bytes).unwrap();
        assert_eq!(
            SqliteDirectory.open(dir, 1).err(),
            Some(Refusal::NotAByteStore)
        );
        assert_eq!(SqliteDirectory.destroy(dir), Err(Refusal::NotAByteStore));
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
    }
    fs::remove_file(&path).unwrap();
    let orphan = dir.join("store.sqlite-wal");
    fs::write(&orphan, b"orphaned sidecar").unwrap();
    assert!(matches!(
        SqliteDirectory.open(dir, 1),
        Err(Refusal::CannotRecover(_))
    ));
    assert_eq!(fs::read(&orphan).unwrap(), b"orphaned sidecar");
    assert!(!path.exists());
    fs::remove_file(orphan).unwrap();

    let store = SqliteDirectory.open(dir, 1).unwrap();
    SqliteDirectory.close(store).unwrap();
    let db = Connection::open(&path).unwrap();
    db.pragma_update(None, "user_version", 2).unwrap();
    db.close().unwrap();
    let before = fs::read(&path).unwrap();
    assert_eq!(
        SqliteDirectory.open(dir, 1).err(),
        Some(Refusal::UnsupportedFormat { version: 2 })
    );
    assert_eq!(
        SqliteDirectory.destroy(dir),
        Err(Refusal::UnsupportedFormat { version: 2 })
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(SIDECARS.into_iter().all(|name| !dir.join(name).exists()));

    fs::write(&path, &before[..74]).unwrap();
    let refusal = SqliteDirectory.open(dir, 1).err();
    assert!(matches!(refusal, Some(Refusal::CannotRecover(reason)) if reason.contains("header")));
    assert_eq!(fs::read(&path).unwrap(), before[..74]);
}

#[test]
fn seeded_sqlite_abort_rolls_back_every_change() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = SqliteDirectory.open(temp.path(), 1).unwrap();
    let initial = Batch::new([put(1, vec![11])]).unwrap();
    store.commit(&initial, Durability::Strict).unwrap();
    let before = read_epoch(&store.db).unwrap();
    store
        .db
        .execute_batch(
            "CREATE TRIGGER refuse_second BEFORE INSERT ON kv WHEN new.k=X'02' BEGIN
         SELECT raise(ABORT,'forced abort'); END",
        )
        .unwrap();
    let batch = Batch::new([Operation::Delete(vec![1]), put(2, vec![22])]).unwrap();
    let error = store.commit(&batch, Durability::Strict);
    assert!(
        matches!(error, Err(Refusal::CannotRecover(ref why)) if why.contains("forced abort")),
        "{error:?}"
    );
    assert_eq!(read_epoch(&store.db).unwrap(), before);
    assert_eq!(
        store.get_many(&[&[1], &[2]]).unwrap(),
        [Some(vec![11]), None]
    );
    store
        .db
        .execute_batch("DROP TRIGGER refuse_second")
        .unwrap();
    SqliteDirectory.close(store).unwrap();
    let mut reopened = SqliteDirectory.open(temp.path(), 1).unwrap();
    assert_eq!(
        reopened.get_many(&[&[1], &[2]]).unwrap(),
        [Some(vec![11]), None]
    );
    reopened.commit(&batch, Durability::Strict).unwrap();
    assert_eq!(
        reopened.get_many(&[&[1], &[2]]).unwrap(),
        [None, Some(vec![22])]
    );
}

#[test]
fn seeded_full_store_refuses_the_whole_batch() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = SqliteDirectory.open(temp.path(), 1).unwrap();
    assert_eq!(
        scalar::<i64>(&store.db, "PRAGMA max_page_count=2").unwrap(),
        2
    );
    let batch = Batch::new([put(1, vec![11]), put(2, vec![22; 512 * 1024])]).unwrap();
    assert_eq!(
        store.commit(&batch, Durability::Relaxed),
        Err(Refusal::Full)
    );
    assert_eq!(store.get_many(&[&[1], &[2]]).unwrap(), [None, None]);
    store
        .commit(
            &Batch::new([put(1, vec![11])]).unwrap(),
            Durability::Relaxed,
        )
        .unwrap();
    assert_eq!(store.get(&[1]).unwrap(), Some(vec![11]));
}

#[test]
fn strict_empty_commit_syncs_after_relaxed_writes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut store = SqliteDirectory.open(dir, 1).unwrap();
    let reader = Connection::open(dir.join(FILE)).unwrap();
    let tx = reader.unchecked_transaction().unwrap();
    assert!(read(&tx, EPOCH_KEY).unwrap().is_some());
    for value in [11, 22] {
        let batch = Batch::new([put(1, vec![value])]).unwrap();
        store.commit(&batch, Durability::Relaxed).unwrap();
        assert_eq!(scalar::<i64>(&store.db, "PRAGMA synchronous").unwrap(), 1);
        let wal = dir.join("store.sqlite-wal");
        let relaxed_length = fs::metadata(&wal).unwrap().len();
        let relaxed_stamp = read_epoch(&store.db).unwrap().1;
        store.commit(&Batch::default(), Durability::Strict).unwrap();
        assert_eq!(scalar::<i64>(&store.db, "PRAGMA synchronous").unwrap(), 2);
        assert_ne!(read_epoch(&store.db).unwrap().1, relaxed_stamp);
        assert!(fs::metadata(&wal).unwrap().len() > relaxed_length);
    }
    assert_eq!(read(&tx, &[1]).unwrap(), None);
    tx.commit().unwrap();
    assert_eq!(read(&reader, &[1]).unwrap(), Some(vec![22]));
}

#[test]
fn a_range_keeps_one_committed_state_across_a_real_write() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut reader = SqliteDirectory.open(dir, 1).unwrap();
    reader
        .commit(
            &Batch::new([put(1, vec![11]), put(2, vec![22])]).unwrap(),
            Durability::Relaxed,
        )
        .unwrap();
    let mut writer = SqliteDirectory.open(dir, 2).unwrap();
    let changes = Batch::new([Operation::Delete(vec![2]), put(3, vec![33])]).unwrap();
    let mut snapshot = Vec::new();
    reader
        .range(
            Range {
                lo: Bound::Unbounded,
                hi: Bound::Unbounded,
                reverse: false,
                limit: 10,
            },
            &mut |key, _| {
                if snapshot.is_empty() {
                    writer.commit(&changes, Durability::Strict).unwrap();
                    assert_eq!(reader.get(&[2]), Ok(Some(vec![22])));
                    assert_eq!(
                        reader.get_many(&[&[2], &[3]]),
                        Ok(vec![Some(vec![22]), None])
                    );
                    let mut nested = Vec::new();
                    reader
                        .range(
                            Range {
                                lo: Bound::Unbounded,
                                hi: Bound::Unbounded,
                                reverse: false,
                                limit: 10,
                            },
                            &mut |key, _| {
                                nested.push(key.to_vec());
                                true
                            },
                        )
                        .unwrap();
                    assert_eq!(nested, [vec![1], vec![2]]);
                    reader.space().unwrap();
                }
                snapshot.push(key.to_vec());
                true
            },
        )
        .unwrap();
    assert_eq!(snapshot, [vec![1], vec![2]]);
    assert_eq!(
        reader.get_many(&[&[1], &[2], &[3]]).unwrap(),
        [Some(vec![11]), None, Some(vec![33])]
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_sqlite_work_follows_requests_and_rows_visited() {
    use rusqlite::StatementStatus::VmStep;
    use std::time::Instant;

    // A point lookup takes at most 20 VM steps. One range seek takes at most
    // 60, including the two metadata rows and exhaustion, plus 20 per row
    // visited. A single changed row takes at most 40, two metadata reads cost
    // at most 40, and the strict metadata write costs at most 40 more.
    const SCAN: &str = range_query!("+k ASC");
    for retained in [128_u32, 1024] {
        let temp = tempfile::tempdir().unwrap();
        let mut store = SqliteDirectory.open(temp.path(), 1).unwrap();
        let initial =
            Batch::new((0..retained).map(|id| Operation::Put(id.to_be_bytes().to_vec(), vec![1])))
                .unwrap();
        store.commit(&initial, Durability::Relaxed).unwrap();

        let steps = |db: &Connection, sql| {
            let statement = db.prepare_cached(sql).unwrap();
            let count = statement.get_status(VmStep);
            statement.reset_status(VmStep);
            count
        };
        let key = 0_u32.to_be_bytes();
        let other = 1_u32.to_be_bytes();
        steps(&store.db, GET);
        let started = Instant::now();
        assert_eq!(store.get(&key).unwrap(), Some(vec![1]));
        let get = steps(&store.db, GET);
        assert!(get <= 20);
        assert_eq!(
            store.get_many(&[&other, &key, &key]).unwrap(),
            [Some(vec![1]), Some(vec![1]), Some(vec![1])]
        );
        let many = steps(&store.db, GET);
        assert!(many <= 20 * 3);

        let mut ranges = Vec::new();
        let upper = retained.to_be_bytes();
        for reverse in [false, true] {
            for lo in [
                Bound::Unbounded,
                Bound::Included(&key[..]),
                Bound::Excluded(&key[..]),
            ] {
                for hi in [
                    Bound::Unbounded,
                    Bound::Included(&upper[..]),
                    Bound::Excluded(&upper[..]),
                ] {
                    let sql = RANGE_SQL[usize::from(reverse)];
                    for (limit, stop) in [(3, 3), (usize::MAX, 3), (1, 1)] {
                        let mut delivered = 0;
                        store
                            .range(
                                Range {
                                    lo,
                                    hi,
                                    limit,
                                    reverse,
                                },
                                &mut |_, _| {
                                    delivered += 1;
                                    delivered < stop
                                },
                            )
                            .unwrap();
                        let work = steps(&store.db, sql);
                        assert_eq!(delivered, stop);
                        assert!(work <= 60 + 20 * delivered);
                        ranges.push(work);
                    }
                }
            }
        }
        let mut delivered = 0;
        visit_rows(
            &store.db,
            SCAN,
            (&[], false),
            (&[255; MAX_KEY_BYTES + 1], false),
            3,
            &mut |key, value| {
                assert_eq!(key, (delivered as u32).to_be_bytes());
                assert_eq!(value, [1]);
                delivered += 1;
                true
            },
        )
        .unwrap();
        let scan = steps(&store.db, SCAN);
        assert_eq!(delivered, 3);
        assert!(
            scan > 60 + 20 * delivered,
            "the range law accepted {scan} VM steps"
        );

        let batch = Batch::new([
            Operation::Put(key.to_vec(), vec![7]),
            Operation::Delete(other.to_vec()),
        ])
        .unwrap();
        steps(&store.db, PUT);
        let mut commits = Vec::new();
        for (durability, fixed) in [(Durability::Relaxed, 40), (Durability::Strict, 80)] {
            store.commit(&batch, durability).unwrap();
            let work = [GET, PUT, DELETE]
                .into_iter()
                .map(|sql| steps(&store.db, sql))
                .sum::<i32>();
            assert!(work <= fixed + 40 * 2);
            commits.push(work);
        }
        let space = store.space().unwrap();
        assert!(space.disk > 0 && space.reclaimable <= space.disk);
        let low = ranges.iter().min().unwrap();
        let high = ranges.iter().max().unwrap();
        println!(
            "{retained} retained: get {get}, many {many}, {} ranges {low}–{high}, commit {commits:?}, rejected sort {scan}, {:?}",
            ranges.len(), started.elapsed()
        );
    }
}

#[test]
fn seeded_refusals_preserve_retry_and_host_failure() {
    for (code, expected) in [
        (rusqlite::ffi::SQLITE_BUSY, Refusal::Busy),
        (rusqlite::ffi::SQLITE_LOCKED, Refusal::Busy),
        (rusqlite::ffi::SQLITE_INTERRUPT, Refusal::Busy),
        (
            rusqlite::ffi::SQLITE_IOERR,
            Refusal::HostFailure("read failed".into()),
        ),
        (
            rusqlite::ffi::SQLITE_CORRUPT,
            Refusal::CannotRecover("read failed".into()),
        ),
    ] {
        assert_eq!(
            sqlite_refusal(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(code),
                Some("read failed".into()),
            )),
            expected
        );
    }
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("file");
    fs::write(&file, []).unwrap();
    assert!(matches!(
        SqliteDirectory.open(&file.join("store"), 1),
        Err(Refusal::HostFailure(_))
    ));
    assert_eq!(io_refusal(io::ErrorKind::StorageFull.into()), Refusal::Full);
    assert_eq!(
        io_refusal(io::ErrorKind::QuotaExceeded.into()),
        Refusal::Full
    );
    #[cfg(target_os = "linux")]
    {
        use std::io::Write;
        let error = OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .unwrap()
            .write_all(&[1])
            .unwrap_err();
        assert_eq!(io_refusal(error), Refusal::Full);
    }
    if let Some(path) = std::env::var_os("EXACT_STORE_FULL_FILE") {
        use std::io::Write;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .unwrap();
        let block = vec![0x5a; 256 * 1024];
        let error = (0..80)
            .try_for_each(|_| file.write_all(&block))
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::StorageFull);
        println!("a direct file write returned {}", error.kind());
        assert_eq!(io_refusal(error), Refusal::Full);
    }
}

#[test]
fn seeded_interrupted_open_discards_staging_file() {
    const DIRECTORY: &str = "EXACT_STORE_INTERRUPTED_DIR";
    const STAGE: &str = "EXACT_STORE_INTERRUPTED_STAGE";
    if let (Some(dir), Ok(stop)) = (std::env::var_os(DIRECTORY), std::env::var(STAGE)) {
        let _ = open(Path::new(&dir), 9, |stage| {
            if stage == stop {
                std::process::exit(42);
            }
        });
        panic!("open did not reach the requested stop {stop}");
    }

    for stage in ["created", "uncommitted", "committed", "closed", "renamed"] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "native::tests::seeded_interrupted_open_discards_staging_file",
            ])
            .env(DIRECTORY, dir)
            .env(STAGE, stage)
            .output()
            .unwrap();
        assert_eq!(status.status.code(), Some(42), "{stage}: {status:?}");
        assert_eq!(dir.join(FILE).exists(), stage == "renamed", "{stage}");
        for sidecar in SIDECARS {
            assert!(!dir.join(sidecar).exists(), "{stage}: {sidecar}");
        }
        let epoch = if stage == "renamed" { 9 } else { 1 };
        let store = SqliteDirectory.open(dir, epoch).unwrap();
        assert_eq!(store.get(&[1]), Ok(None));
        SqliteDirectory.close(store).unwrap();
        for name in STAGED {
            assert!(!dir.join(name).exists(), "{stage}: {name}");
        }
    }

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for name in STAGED {
        fs::write(dir.join(name), []).unwrap();
    }
    let store = SqliteDirectory.open(dir, 1).unwrap();
    SqliteDirectory.close(store).unwrap();
    assert!(STAGED.into_iter().all(|name| !dir.join(name).exists()));
}

#[test]
fn seeded_concurrent_creation_is_busy_before_publication() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let store = open(dir, 1, |stage| {
        assert_eq!(
            SqliteDirectory.open(dir, 2).err(),
            Some(Refusal::Busy),
            "{stage}"
        );
    })
    .unwrap();
    let mut newer = SqliteDirectory.open(dir, 2).unwrap();
    newer
        .commit(&Batch::new([put(2, vec![22])]).unwrap(), Durability::Strict)
        .unwrap();
    assert_eq!(store.get(&[2]), Ok(Some(vec![22])));
}

#[test]
fn seeded_identity_is_in_the_first_hundred_bytes() {
    let temp = tempfile::tempdir().unwrap();
    let store = SqliteDirectory.open(temp.path(), 1).unwrap();
    SqliteDirectory.close(store).unwrap();
    let bytes = fs::read(temp.path().join(FILE)).unwrap();
    assert_eq!(&bytes[68..72], b"EXST");
    assert_eq!(&bytes[60..64], &1_u32.to_be_bytes());
}

#[test]
fn seeded_destroy_refuses_a_live_handle() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut store = SqliteDirectory.open(dir, 1).unwrap();
    let batch = Batch::new([put(1, vec![11])]).unwrap();
    store.commit(&batch, Durability::Strict).unwrap();
    assert_eq!(SqliteDirectory.destroy(dir), Err(Refusal::Busy));
    assert_eq!(store.get(&[1]), Ok(Some(vec![11])));
    SqliteDirectory.close(store).unwrap();
    fs::write(dir.join("unrelated"), b"keep").unwrap();
    SqliteDirectory.destroy(dir).unwrap();
    assert_eq!(fs::read(dir.join("unrelated")).unwrap(), b"keep");
    assert!([FILE]
        .into_iter()
        .chain(SIDECARS)
        .all(|name| !dir.join(name).exists()));
    let store = SqliteDirectory.open(dir, 0).unwrap();
    assert_eq!(store.get(&[1]), Ok(None));
    SqliteDirectory.close(store).unwrap();
}

#[test]
fn destroy_refuses_a_handle_in_another_process() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};

    const DIRECTORY: &str = "EXACT_STORE_BUSY_DIR";
    if let Some(dir) = std::env::var_os(DIRECTORY) {
        let mut store = SqliteDirectory.open(Path::new(&dir), 1).unwrap();
        store
            .commit(&Batch::new([put(1, vec![11])]).unwrap(), Durability::Strict)
            .unwrap();
        println!("store-ready");
        io::stdout().flush().unwrap();
        let mut ready = [0];
        io::stdin().read_exact(&mut ready).unwrap();
        SqliteDirectory.close(store).unwrap();
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "native::tests::destroy_refuses_a_handle_in_another_process",
            "--nocapture",
        ])
        .env(DIRECTORY, temp.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    assert!(lines.any(|line| line.unwrap() == "store-ready"));
    let refused = SqliteDirectory.destroy(temp.path());
    child.stdin.take().unwrap().write_all(&[1]).unwrap();
    assert!(child.wait().unwrap().success());
    assert_eq!(refused, Err(Refusal::Busy));
    let store = SqliteDirectory.open(temp.path(), 1).unwrap();
    assert_eq!(store.get(&[1]), Ok(Some(vec![11])));
    SqliteDirectory.close(store).unwrap();
    SqliteDirectory.destroy(temp.path()).unwrap();
}

#[test]
fn seeded_open_recovers_a_destroy_stopped_before_unlink() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut store = SqliteDirectory.open(dir, 2).unwrap();
    store
        .commit(&Batch::new([put(1, vec![11])]).unwrap(), Durability::Strict)
        .unwrap();
    SqliteDirectory.close(store).unwrap();
    let db = Connection::open(dir.join(FILE)).unwrap();
    assert_eq!(
        scalar::<String>(&db, "PRAGMA journal_mode=DELETE").unwrap(),
        "delete"
    );
    db.close().unwrap();

    assert_eq!(
        SqliteDirectory.open(dir, 1).err(),
        Some(Refusal::Superseded {
            requested: 1,
            recorded: 2
        })
    );
    let db = Connection::open(dir.join(FILE)).unwrap();
    assert_eq!(
        scalar::<String>(&db, "PRAGMA journal_mode").unwrap(),
        "delete"
    );
    db.close().unwrap();
    let store = SqliteDirectory.open(dir, 2).unwrap();
    assert_eq!(
        scalar::<String>(&store.db, "PRAGMA journal_mode").unwrap(),
        "wal"
    );
    assert_eq!(store.get(&[1]), Ok(Some(vec![11])));
    SqliteDirectory.close(store).unwrap();
}

#[cfg(debug_assertions)]
fn trace_count(
    db: &mut Connection,
    event: rusqlite::trace::TraceEventCodes,
    count: impl Fn(rusqlite::trace::TraceEvent<'_>) -> usize + Send + 'static,
) -> std::sync::Arc<std::sync::atomic::AtomicUsize> {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let total = Arc::new(AtomicUsize::new(0));
    let observed = total.clone();
    db.trace_v2(
        event,
        Some(move |event: rusqlite::trace::TraceEvent<'_>| {
            observed.fetch_add(count(event), Ordering::Relaxed);
        }),
    )
    .unwrap();
    total
}

#[cfg(debug_assertions)]
#[test]
fn seeded_synchronous_is_only_prepared_on_change() {
    use rusqlite::trace::{TraceEvent, TraceEventCodes};
    use std::sync::atomic::Ordering;
    use std::time::Instant;

    const MODES: [Durability; 5] = [
        Durability::Strict,
        Durability::Strict,
        Durability::Relaxed,
        Durability::Relaxed,
        Durability::Strict,
    ];
    for retained in [128_u32, 1024] {
        let temp = tempfile::tempdir().unwrap();
        let mut store = SqliteDirectory.open(temp.path(), 1).unwrap();
        let initial =
            Batch::new((0..retained).map(|id| Operation::Put(id.to_be_bytes().to_vec(), vec![1])))
                .unwrap();
        store.commit(&initial, Durability::Strict).unwrap();
        let batch = Batch::new([put(1, vec![11])]).unwrap();
        let prepares = trace_count(&mut store.db, TraceEventCodes::SQLITE_TRACE_STMT, |event| {
            usize::from(matches!(event, TraceEvent::Stmt(_, sql) if sql.contains("synchronous")))
        });
        let started = Instant::now();
        for mode in MODES {
            store.commit(&batch, mode).unwrap();
        }
        let normal = prepares.swap(0, Ordering::Relaxed);
        assert_eq!(normal, 2);
        let elapsed = started.elapsed();
        for mode in MODES {
            store.durability = match mode {
                Durability::Strict => Durability::Relaxed,
                Durability::Relaxed => Durability::Strict,
            };
            store.commit(&batch, mode).unwrap();
        }
        let seeded = prepares.load(Ordering::Relaxed);
        assert!(seeded > 2);
        println!(
            "{retained} retained: {normal} synchronous prepares, seeded {seeded}, {elapsed:?}"
        );
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_space_reads_no_rows() {
    use rusqlite::trace::{TraceEvent, TraceEventCodes};
    use rusqlite::StatementStatus::VmStep;
    use std::sync::atomic::Ordering;
    use std::time::Instant;

    for retained in [128_u32, 1024] {
        let temp = tempfile::tempdir().unwrap();
        let mut store = SqliteDirectory.open(temp.path(), 1).unwrap();
        let initial =
            Batch::new((0..retained).map(|id| Operation::Put(id.to_be_bytes().to_vec(), vec![1])))
                .unwrap();
        store.commit(&initial, Durability::Relaxed).unwrap();
        let observed = trace_count(
            &mut store.db,
            TraceEventCodes::SQLITE_TRACE_PROFILE,
            |event| match event {
                TraceEvent::Profile(statement, _) => statement.get_status(VmStep) as usize,
                _ => 0,
            },
        );
        let check = |inspect: fn(&Sqlite) -> Result<Space, Refusal>| {
            observed.store(0, Ordering::Relaxed);
            let began = Instant::now();
            let result = inspect(&store).unwrap();
            assert!(result.disk > 0 && result.reclaimable <= result.disk);
            (observed.load(Ordering::Relaxed), began.elapsed())
        };
        let (steps, elapsed) = check(Sqlite::space);
        assert_eq!(steps, 0);
        let (seeded, seeded_elapsed) = check(|store| {
            // The old space implementation walks every logical row.
            let _: i64 = scalar(&store.db, "SELECT sum(length(k)+length(v)) FROM kv")?;
            store.space()
        });
        assert!(seeded > 0, "space work limit accepted the row walk");
        println!("{retained} retained: space {steps} VM steps in {elapsed:?}, seeded {seeded} in {seeded_elapsed:?}");
    }
}

#[test]
fn checkpoint_is_explicit() {
    let temp = tempfile::tempdir().unwrap();
    let store = SqliteDirectory.open(temp.path(), 1).unwrap();
    assert_eq!(
        scalar::<i64>(&store.db, "PRAGMA wal_autocheckpoint").unwrap(),
        0
    );
}

#[test]
fn seeded_checkpoint_backpressure_leaves_the_commit_unpublished() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut store = SqliteDirectory.open(dir, 1).unwrap();
    let initial = Batch::new([put(1, vec![11])]).unwrap();
    store.commit(&initial, Durability::Strict).unwrap();
    let reader = Connection::open(dir.join(FILE)).unwrap();
    let snapshot = reader.unchecked_transaction().unwrap();
    assert_eq!(read(&snapshot, &[1]).unwrap(), Some(vec![11]));

    store.wal_limit = 1;
    let changes = Batch::new([put(1, vec![22])]).unwrap();
    assert_eq!(
        store.commit(&changes, Durability::Strict),
        Err(Refusal::Busy)
    );
    assert_eq!(store.get(&[1]), Ok(Some(vec![11])));
    store.wal_limit = u64::MAX;
    store.commit(&changes, Durability::Strict).unwrap();
    assert!(store.maintain().unwrap());
    assert_eq!(read(&snapshot, &[1]).unwrap(), Some(vec![11]));
    snapshot.commit().unwrap();
    assert!(!store.maintain().unwrap());
    assert_eq!(store.get(&[1]), Ok(Some(vec![22])));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_checkpoint_runs_only_when_maintenance_falls_behind() {
    checkpoint_work(40, 16);
}

#[cfg(debug_assertions)]
#[test]
#[ignore = "the hourly store unit measures device flushes"]
fn hourly_checkpoint_runs_only_when_maintenance_falls_behind() {
    checkpoint_work(2_001, MAX_WAL_PAGES);
}

#[cfg(debug_assertions)]
fn checkpoint_work(commits: u32, bound: u64) {
    use rusqlite::trace::{TraceEvent, TraceEventCodes};
    use std::sync::atomic::Ordering;
    use std::time::Instant;

    std::thread::scope(|scope| {
        let scenarios: Vec<_> = [(true, 128_u32), (false, 128), (true, 1024), (false, 1024)]
            .into_iter().map(|(maintain, retained)| scope.spawn(move || {
            let temp = tempfile::tempdir().unwrap();
            let dir = temp.path();
            let mut store = SqliteDirectory.open(dir, 1).unwrap();
            let initial = Batch::new((0..retained).map(|id| Operation::Put(
                id.to_be_bytes().to_vec(), vec![1],
            ))).unwrap();
            store.commit(&initial, Durability::Strict).unwrap();
            let checkpoints = trace_count(&mut store.db, TraceEventCodes::SQLITE_TRACE_STMT, |event| {
                usize::from(matches!(event, TraceEvent::Stmt(_, sql) if sql == TRUNCATE))
            });
            let started = Instant::now();
            let mut peak = 0;
            let mut previous = store.get(&[1]).unwrap();
            let frame = FRAME_HEADER + u64::from(scalar::<u32>(&store.db, "PRAGMA page_size").unwrap());
            store.wal_limit = WAL_HEADER + frame * bound;
            for value in 0..commits {
                let value = value.to_be_bytes().to_vec();
                let batch = Batch::new([put(1, value.clone())]).unwrap();
                store.commit(&batch, Durability::Strict).unwrap();
                peak = peak.max(file_bytes(dir, WAL).unwrap());
                assert_eq!(store.get(&[1]).unwrap(), Some(value.clone()));
                assert_ne!(previous, Some(value.clone()));
                previous = Some(value);
                if maintain {
                    assert!(!store.maintain().unwrap());
                }
            }
            let pages = peak.saturating_sub(WAL_HEADER).div_ceil(frame);
            let checkpoints = checkpoints.load(Ordering::Relaxed);
            if maintain {
                assert!(pages < bound);
                assert_eq!(checkpoints, 0);
            } else {
                assert!(pages <= bound + 2);
                assert!(checkpoints > 0 && checkpoints <= commits as usize / (bound as usize / 2));
            }
            println!("{retained} retained, maintain {maintain}: {commits} strict commits, peak {pages} frames, {checkpoints} commit checkpoints, {:?}", started.elapsed());
        })).collect();
        for scenario in scenarios {
            scenario.join().unwrap();
        }
    });
}

#[cfg(not(debug_assertions))]
#[test]
fn checkpoint_bounds_the_log_on_the_release_path() {
    for maintain in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let mut store = SqliteDirectory.open(dir, 1).unwrap();
        let frame = FRAME_HEADER + u64::from(scalar::<u32>(&store.db, "PRAGMA page_size").unwrap());
        store.wal_limit = WAL_HEADER + 8 * frame;
        let mut peak = 0;
        for value in 0..24 {
            let batch = Batch::new([put(1, vec![value])]).unwrap();
            store.commit(&batch, Durability::Strict).unwrap();
            assert_eq!(store.get(&[1]).unwrap(), Some(vec![value]));
            peak = peak.max(file_bytes(dir, WAL).unwrap());
            if maintain {
                assert!(!store.maintain().unwrap());
            }
        }
        assert!(peak <= WAL_HEADER + 9 * frame);
        if maintain {
            assert!(peak < store.wal_limit);
        } else {
            assert!(peak > store.wal_limit);
        }
    }
}
