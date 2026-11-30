use std::{fs, path::Path, rc::Rc};

use exact_store_api::StoreDirectory;
use exact_store_sqlite::SqliteDirectory;
use exact_sync_api::{Availability, Edit, Written};
use exact_sync_writer::{Reply, Work, Writer};

use super::{native, partition, road::add, root, step, Call, Observed};

fn drain<D: StoreDirectory>(writer: &mut Writer<'_, D, usize>, observed: &Observed) -> usize {
    for slices in 0..256 {
        assert!(writer.step().is_none());
        let calls = observed.take_calls();
        if calls.is_empty() {
            return slices;
        }
        assert_eq!(calls, [Call::Maintain], "one store slice per empty step");
    }
    panic!("maintenance did not come to rest");
}

fn bytes(path: &Path) -> u64 {
    fs::read_dir(path)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            let metadata = entry.metadata().unwrap();
            if metadata.is_dir() {
                bytes(&entry.path())
            } else {
                metadata.len()
            }
        })
        .sum()
}

fn history<D: StoreDirectory>(
    directory: D,
    path: &Path,
    maintain: bool,
    draft_bytes: usize,
) -> (u64, usize) {
    let observed = Rc::new(Observed::default());
    let mut config = partition(1);
    config.limits.pending = 200;
    config.limits.kept = 200;
    let mut writer = Writer::launch(observed.directory(directory), path, config).unwrap();
    assert!(matches!(
        step(&mut writer, 0, Work::Certify),
        Reply::Certified(Availability::Ready)
    ));
    if maintain {
        observed.take_calls();
        drain(&mut writer, &observed);
    }
    let mut first_write_slices = 0;
    for number in 1..=200 {
        let work = Work::Write {
            intent: add(b"saved note"),
            edits: vec![Edit {
                key: b"draft".to_vec(),
                value: Some(vec![number as u8; draft_bytes]),
            }],
        };
        let reply = step(&mut writer, number, work);
        assert!(
            matches!(reply, Reply::Written(Written::Saved { handle, .. }) if handle.number == number as u64),
            "{path:?}, write {number}: {reply:?}, {} bytes",
            bytes(path)
        );
        if maintain {
            observed.take_calls();
            let slices = drain(&mut writer, &observed);
            if number == 1 {
                first_write_slices = slices;
            }
        }
    }
    assert_eq!(writer.waiting(), Some(200));
    (bytes(path), first_write_slices)
}

fn maintenance_bounds_size<D: StoreDirectory>(directory: impl Fn() -> D, name: &str) {
    let root = root();
    let draft_bytes = 10 * 1024;
    let (tended, slices) = history(directory(), &root.path().join("tended"), true, draft_bytes);
    let (untended, _) = history(
        directory(),
        &root.path().join("untended"),
        false,
        draft_bytes,
    );
    println!("{name}: {slices} slice(s), {tended} vs {untended} bytes");
    assert!(tended < untended, "{name} maintenance must bound size");
}

#[test]
#[ignore = "200 strict writes on each native directory exceed a tenth of a processor second"]
fn hourly_native_maintenance_bounds_partition_size() {
    maintenance_bounds_size(native, "native");
}

// Give only this comparison room to grow beyond the regular WAL admission
// ceiling. The measured handles are reserved on both sides.
struct ReservedSqlite;

impl StoreDirectory for ReservedSqlite {
    type Handle = <SqliteDirectory as StoreDirectory>::Handle;

    fn open(&self, path: &Path, epoch: u64) -> Result<Self::Handle, exact_store_api::Refusal> {
        SqliteDirectory::open_exclusive(path, epoch)
    }

    fn open_next(&self, path: &Path) -> Result<(Self::Handle, u64), exact_store_api::Refusal> {
        let (handle, epoch) = SqliteDirectory.open_next(path)?;
        SqliteDirectory.close(handle)?;
        self.open(path, epoch).map(|handle| (handle, epoch))
    }

    fn close(&self, handle: Self::Handle) -> Result<(), exact_store_api::Refusal> {
        SqliteDirectory.close(handle)
    }

    fn destroy(&self, path: &Path) -> Result<(), exact_store_api::Refusal> {
        SqliteDirectory.destroy(path)
    }
}

#[test]
#[ignore = "200 strict writes on each reserved directory exceed a tenth of a processor second"]
fn hourly_sqlite_maintenance_bounds_partition_size() {
    maintenance_bounds_size(|| ReservedSqlite, "SQLite reserved");
}

#[test]
#[ignore = "two histories of 200 strict writes take eleven seconds of clock where a strict commit flushes"]
fn hourly_sqlite_default_untended_saves_200_writes() {
    let root = root();
    let (tended, slices) = history(SqliteDirectory, &root.path().join("sqlite-tended"), true, 1);
    println!("SQLite default tended: {slices} slice(s), {tended} bytes");
    let (untended, _) = history(
        SqliteDirectory,
        &root.path().join("sqlite-untended"),
        false,
        1,
    );
    println!("SQLite default untended: {untended} bytes");
}

#[test]
fn empty_step_pays_initial_debt_then_calls_no_store_method() {
    let root = root();
    let observed = Rc::new(Observed::default());
    let mut writer = Writer::<_, ()>::launch(
        observed.directory(SqliteDirectory),
        &root.path().join("notes"),
        partition(1),
    )
    .unwrap();
    assert!(writer.owed());
    assert!(!observed.take_calls().is_empty());

    assert!(writer.step().is_none());
    assert_eq!(observed.take_calls(), [Call::Maintain]);
    assert!(!writer.owed());
    for _ in 0..2 {
        assert!(writer.step().is_none());
        assert_eq!(observed.take_calls(), [], "the store owes no slice");
    }
}

fn write() -> Work {
    Work::Write {
        intent: add(b"saved note"),
        edits: vec![],
    }
}

#[test]
fn posted_write_leaves_the_slice_for_an_empty_step() {
    let root = root();
    let observed = Rc::new(Observed::default());
    let mut writer = Writer::launch(
        observed.directory(native()),
        &root.path().join("notes"),
        partition(1),
    )
    .unwrap();
    assert!(matches!(
        step(&mut writer, 0, Work::Certify),
        Reply::Certified(Availability::Ready)
    ));
    observed.take_calls();
    drain(&mut writer, &observed);

    assert!(matches!(
        step(&mut writer, 1, write()),
        Reply::Written(Written::Saved { .. })
    ));
    let posted = observed.take_calls();
    assert!(
        !posted.contains(&Call::Maintain),
        "only empty steps run a slice"
    );
    assert_eq!(
        posted
            .iter()
            .filter(|call| **call == Call::Commit(exact_store_api::Durability::Strict))
            .count(),
        1
    );
    assert!(writer.step().is_none());
    assert_eq!(observed.take_calls(), [Call::Maintain]);
}

#[test]
fn a_slice_leaves_all_reads_equal() {
    let root = root();
    let observed = Rc::new(Observed::default());
    let mut writer = Writer::launch(
        observed.directory(native()),
        &root.path().join("notes"),
        partition(1),
    )
    .unwrap();
    assert!(matches!(
        step(&mut writer, 0, Work::Certify),
        Reply::Certified(Availability::Ready)
    ));
    let Reply::Written(Written::Saved { handle, .. }) = step(&mut writer, 1, write()) else {
        panic!("the write should be saved");
    };
    let reads = |writer: &Writer<'_, _, _>| {
        (
            writer.window(),
            writer.writes(),
            writer.waiting(),
            writer.poll(handle),
            writer.request(),
            writer.availability(),
            writer.stopped(),
            writer.held(),
            writer.revision(),
            writer.epoch(),
            writer.failure(),
            writer.retired(),
        )
    };
    observed.take_calls();

    let before = reads(&writer);
    assert!(writer.step().is_none());
    assert_eq!(reads(&writer), before, "the slice leaves all reads equal");
    assert_eq!(observed.take_calls(), [Call::Maintain]);
}

#[test]
fn a_failed_slice_fences_the_engine_and_recovers_once() {
    for reopen_fails in [false, true] {
        let root = root();
        let observed = Rc::new(Observed::default());
        let mut writer = Writer::launch(
            observed.directory(native()),
            &root.path().join("notes"),
            partition(1),
        )
        .unwrap();
        assert!(matches!(
            step(&mut writer, 0, Work::Certify),
            Reply::Certified(Availability::Ready)
        ));
        observed.take_calls();
        observed.fail_maintain.set(true);
        observed.fail_open.set(reopen_fails);

        assert!(writer.step().is_none());
        let calls = observed.take_calls();
        assert_eq!(
            calls.get(..2),
            Some([Call::Maintain, Call::Open(writer.epoch())].as_slice()),
            "the slice must drop the engine before recovery"
        );
        assert_eq!(
            calls
                .iter()
                .filter(|call| matches!(call, Call::Open(_)))
                .count(),
            1
        );
        if reopen_fails {
            assert!(matches!(writer.availability(), Availability::Failed(_)));
            assert!(writer.step().is_none());
            assert_eq!(
                observed.take_calls(),
                [],
                "empty steps leave retry pacing to the host"
            );
            assert!(writer.recover().is_none());
            assert_eq!(writer.availability(), Availability::Ready);
        } else {
            assert_eq!(writer.availability(), Availability::Ready);
        }

        observed.take_calls();
        let Reply::Written(Written::Saved { handle, key }) = step(&mut writer, 2, write()) else {
            panic!("the write after recovery should be saved");
        };
        assert_eq!(handle.installation, [1; 16]);
        assert_eq!(handle.number, 1);
        assert_eq!(writer.writes().unwrap()[0].handle, handle);
        assert_eq!(writer.window().unwrap()[0].key, key.unwrap());
        assert_eq!(writer.waiting(), Some(1));
        assert_eq!(
            observed
                .take_calls()
                .iter()
                .filter(|call| matches!(call, Call::Commit(_)))
                .count(),
            1
        );
    }
}

#[test]
fn busy_commit_requests_service_and_reapplies_the_batch_once() {
    use exact_store_api::{Durability, Refusal};

    let root = root();
    let observed = Rc::new(Observed::default());
    let mut writer = Writer::launch(
        observed.directory(SqliteDirectory),
        &root.path().join("notes"),
        partition(1),
    )
    .unwrap();
    assert!(matches!(
        step(&mut writer, 0, Work::Certify),
        Reply::Certified(Availability::Ready)
    ));
    observed.take_calls();
    drain(&mut writer, &observed);
    assert!(!writer.owed());

    observed
        .refuse_commits
        .borrow_mut()
        .push_back(Refusal::Busy);
    observed.more_maintain.set(true);
    let answer = step(&mut writer, 1, write());
    assert!(
        matches!(answer, Reply::Written(Written::Saved { handle, .. }) if handle.number == 1),
        "the retry must save: {answer:?}"
    );
    let calls: Vec<_> = observed
        .take_calls()
        .into_iter()
        .filter(|call| matches!(call, Call::Commit(_) | Call::Maintain))
        .collect();
    assert_eq!(
        calls,
        [
            Call::Commit(Durability::Strict),
            Call::Maintain,
            Call::Maintain,
            Call::Commit(Durability::Strict)
        ]
    );
    assert_eq!(writer.waiting(), Some(1));
    assert!(writer.owed());
    assert!(writer.recover().is_none());
}

#[test]
fn busy_reapply_is_final_and_a_busy_read_runs_no_service() {
    use exact_collection_api::Refusal as CollectionRefusal;
    use exact_store_api::{Durability, Refusal};
    use exact_sync_api::{CallError, Failure};
    use exact_sync_device::Error;

    for refusals in [
        [Refusal::Busy, Refusal::Busy].as_slice(),
        &[Refusal::Full],
        &[],
    ] {
        let root = root();
        let observed = Rc::new(Observed::default());
        let mut writer = Writer::launch(
            observed.directory(SqliteDirectory),
            &root.path().join("notes"),
            partition(1),
        )
        .unwrap();
        assert!(matches!(
            step(&mut writer, 0, Work::Certify),
            Reply::Certified(Availability::Ready)
        ));
        observed.take_calls();
        if refusals.is_empty() {
            observed.fail_get.set(Some(Refusal::Busy));
        }
        observed
            .refuse_commits
            .borrow_mut()
            .extend(refusals.iter().cloned());
        let reason = if refusals == [Refusal::Full] {
            CollectionRefusal::Full
        } else {
            CollectionRefusal::Busy
        };
        let answer = step(&mut writer, 1, write());
        assert!(
            matches!(&answer, Reply::Written(Written::StoreFailed(Failure::Commit(CallError::Store(Error::Collection(cause))))) if cause == &reason),
            "the first non-busy refusal or the second busy commit must answer: {answer:?}"
        );
        let calls = observed.take_calls();
        let before_load = calls.iter().take_while(|call| **call != Call::GetMany);
        let attempts = before_load
            .clone()
            .filter(|call| **call == Call::Commit(Durability::Strict))
            .count();
        assert_eq!(attempts, refusals.len());
        assert_eq!(
            before_load.filter(|call| **call == Call::Maintain).count(),
            usize::from(refusals.len() == 2)
        );
        assert_eq!(writer.waiting(), Some(0));
        assert_eq!(writer.held(), None);
    }
}

#[test]
fn a_service_failure_leaves_a_busy_commit_definitely_absent() {
    use exact_collection_api::Refusal as CollectionRefusal;
    use exact_store_api::{Durability, Refusal};
    use exact_sync_api::{CallError, Failure};
    use exact_sync_device::Error;

    let root = root();
    let observed = Rc::new(Observed::default());
    let mut writer = Writer::launch(
        observed.directory(native()),
        &root.path().join("notes"),
        partition(1),
    )
    .unwrap();
    assert!(matches!(
        step(&mut writer, 0, Work::Certify),
        Reply::Certified(Availability::Ready)
    ));
    observed.take_calls();
    observed
        .refuse_commits
        .borrow_mut()
        .push_back(Refusal::Busy);
    observed.fail_maintain.set(true);
    observed.fail_open.set(true);
    let answer = step(&mut writer, 1, write());
    assert!(matches!(
        answer,
        Reply::Written(Written::StoreFailed(Failure::Commit(CallError::Store(
            Error::Collection(CollectionRefusal::Busy)
        ))))
    ));
    let calls: Vec<_> = observed
        .take_calls()
        .into_iter()
        .filter(|call| matches!(call, Call::Commit(_) | Call::Maintain | Call::Open(_)))
        .collect();
    assert_eq!(
        calls,
        [
            Call::Commit(Durability::Strict),
            Call::Maintain,
            Call::Open(writer.epoch())
        ]
    );
    assert_eq!(writer.held(), None);
    assert!(writer.recover().is_none());
    assert_eq!(writer.availability(), Availability::Ready);
    assert_eq!(writer.waiting(), Some(0));
}
