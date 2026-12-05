use super::publication::ANCESTOR_PUBLISHED;
use super::*;

fn temporary_root() -> tempfile::TempDir {
    tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap()
}

#[test]
fn account_collection_partition_numbers_are_stable() {
    for (app, issuer, subject, name, number) in [
        (
            "ab",
            "c",
            "d",
            "e",
            0x9173_1a97_5eba_811d_f5ff_097e_7f1c_4290,
        ),
        (
            "a",
            "bc",
            "d",
            "e",
            0x968d_45c8_947b_a088_b982_b81f_d4ba_2f70,
        ),
        (
            "é",
            "発行",
            "筆者",
            "筆記",
            0x24b4_83e2_0be3_8c8f_05fd_0e79_6f97_0b84,
        ),
        (
            "com.exact.notes",
            "",
            "",
            "notes",
            0x80de_82a2_9446_8239_0d29_2a2e_9998_450c,
        ),
    ] {
        assert_eq!(
            account_collection_partition(app, issuer, subject, name),
            number
        );
        assert_ne!(number, collection_partition(app, name));
    }
}

fn open_as(
    number: fn(&str, &str, &str, &str) -> u128,
    issuer: &str,
    subject: &str,
) -> Result<(), Refusal> {
    let root = temporary_root();
    let path = root.path().join("Origin");
    let directory = |issuer, subject| {
        NativeDirectory::new(
            number("notes-app", issuer, subject, "notes"),
            Default::default(),
        )
    };
    let initial = directory("issuer", "first");
    let (handle, _) = initial.open_next(&path).unwrap();
    initial.close(handle).unwrap();
    let candidate = directory(issuer, subject);
    let (handle, _) = candidate.open_next(&path)?;
    candidate.close(handle)
}

#[test]
fn the_store_refuses_a_different_subject_or_issuer() {
    for (issuer, subject) in [("issuer", "second"), ("other issuer", "first")] {
        assert_eq!(
            open_as(account_collection_partition, issuer, subject),
            Err(Refusal::DifferentPartition)
        );
    }
}

#[test]
fn seeded_account_partition_ignores_subject() {
    let seed: fn(&str, &str, &str, &str) -> u128 =
        |app, issuer, _, name| account_collection_partition(app, issuer, "", name);
    assert_eq!(
        open_as(seed, "issuer", "second"),
        Ok(()),
        "the seed admits another subject"
    );
}

#[test]
fn seeded_account_partition_ignores_issuer() {
    let seed: fn(&str, &str, &str, &str) -> u128 =
        |app, _, subject, name| account_collection_partition(app, "", subject, name);
    assert_eq!(
        open_as(seed, "other issuer", "first"),
        Ok(()),
        "the seed admits another issuer"
    );
}

#[test]
fn missing_ancestors_refuse_staging_names_before_publication() {
    let root = temporary_root();
    let host = NativeDirectory::new(1, Default::default());
    let path = root.path().join("missing/Account.stage/nested/Origin");
    assert_eq!(
        host.open_next(&path).err(),
        Some(damage("a partition directory name ends in .stage"))
    );
    assert!(root.path().read_dir().unwrap().next().is_none());
}

#[test]
fn a_leased_parent_refuses_an_absent_partition_before_invalid_options() {
    let root = temporary_root();
    let parent = root.path().join("parent");
    let host = NativeDirectory::new(1, Default::default());
    let (lease, _) = host.open_next(&parent).unwrap();
    let invalid = NativeDirectory::new(
        1,
        Options {
            slice_bytes: 0,
            ..Default::default()
        },
    );
    let path = parent.join("Origin");
    assert_eq!(invalid.open_next(&path).err(), Some(Refusal::Busy));
    assert!(!path.exists());
    assert!(!parent.join("Origin.stage").exists());
    host.close(lease).unwrap();
}

#[test]
fn a_contender_that_observed_not_found_never_republishes_the_winners_ancestor() {
    use exact_store_faults::NativeOp;
    use std::{sync::mpsc, time::Duration};

    let root = temporary_root();
    let ancestor = root.path().join("account");
    let partition = ancestor.join("Origin");
    let (observed, missing) = mpsc::channel();
    let (resume, published) = mpsc::channel();
    let bound = Duration::from_secs(5);

    std::thread::scope(|scope| {
        let ancestor = &ancestor;
        let partition = &partition;
        let root_marker = root.path().join(ANCESTOR_PENDING);
        let contender = scope.spawn(move || {
            let host = NativeDirectory::new(1, Default::default());
            host.names().inject(move |op| {
                if matches!(op, NativeOp::Exists(path) if *path == root_marker) {
                    observed.send(()).unwrap();
                    published.recv_timeout(bound).unwrap();
                }
                None
            });
            let (handle, _) = host.open_next(partition).unwrap();
            host.close(handle).unwrap();
            let trace = super::clean_tests::take(&host);
            assert!(
                trace.iter().all(|op| match op {
                    NativeOp::Rename(_, from, to) => from != ancestor && to != ancestor,
                    _ => true,
                }),
                "{trace:?}"
            );
            // The winner's witness shows its sync wrote the name: no sync, no move.
            let containing = |op: &&NativeOp| {
                matches!(op, NativeOp::Directory(dir) if Some(dir.as_path()) == ancestor.parent())
            };
            assert_eq!(trace.iter().filter(containing).count(), 0, "{trace:?}");
            assert_eq!(
                trace
                    .iter()
                    .filter(|op| matches!(op, NativeOp::Directory(dir) if dir == ancestor))
                    .count(),
                1
            );
        });
        missing.recv_timeout(bound).unwrap();
        let host = NativeDirectory::new(1, Default::default());
        let (handle, _) = host.open_next(&ancestor.join("Winner")).unwrap();
        host.close(handle).unwrap();
        resume.send(()).unwrap();
        contender.join().unwrap();
    });
}

#[test]
fn staged_ancestor_is_preserved_when_listing_fails_or_finds_foreign_data() {
    use exact_store_faults::NativeOp;

    let root = temporary_root();
    let path = root.path().join("Account/Origin");
    let staged = root.path().join("Account.stage");
    fs::create_dir(&staged).unwrap();
    fs::write(staged.join("foreign"), b"keep").unwrap();
    let host = NativeDirectory::new(1, Default::default());
    let unreadable = staged.clone();
    host.names().inject(move |op| {
        matches!(op, NativeOp::Read(dir) if *dir == unreadable)
            .then_some(io::ErrorKind::Interrupted)
    });
    let refused = host.open_next(&path).err();
    assert!(
        matches!(refused, Some(Refusal::HostFailure(_))),
        "{refused:?}"
    );
    assert!(matches!(
        host.open_next(&path),
        Err(Refusal::CannotRecover(_))
    ));
    assert!(!path.parent().unwrap().exists());
    assert_eq!(fs::read(staged.join("foreign")).unwrap(), b"keep");
}

#[test]
fn staged_ancestor_reports_iteration_errors_at_either_entry() {
    let root = temporary_root();
    fs::write(root.path().join("foreign"), b"keep").unwrap();
    for position in [0, 1] {
        let entries = fs::read_dir(root.path()).unwrap().take(position);
        let error = io::Error::new(io::ErrorKind::Interrupted, "staged ancestor iteration");
        assert_eq!(
            publication::staged_entries(entries.chain(std::iter::once(Err(error))), false),
            Err(Refusal::HostFailure("staged ancestor iteration".into()))
        );
    }
}

#[derive(Clone, Copy, Debug)]
enum Interrupted {
    Exit,
    FailedRollback,
    OccupiedStage,
}

fn interrupted_ancestor(cut: Interrupted) {
    use super::{clean_tests::take, cuts_tests::Base, explore_tests::materialize};
    use exact_store_api::Operation;
    use exact_store_faults::NativeOp;

    let root = temporary_root();
    let base = Base::take(root.path().to_owned());
    let ancestor = root.path().join("Account");
    let staged = root.path().join("Account.stage");
    let path = ancestor.join("nested/Origin");
    let host = NativeDirectory::new(1, Default::default());
    let parent = root.path().to_owned();
    let occupied = staged.clone();
    let failures = if matches!(cut, Interrupted::FailedRollback) {
        2
    } else {
        1
    };
    host.names().inject_failures(failures, move |op| {
        if matches!(op, NativeOp::Directory(dir) if *dir == parent) {
            match cut {
                Interrupted::Exit => panic!("exit before the ancestor's parent sync"),
                Interrupted::FailedRollback => return Some(io::ErrorKind::Other),
                Interrupted::OccupiedStage => {
                    // A nonempty destination makes the real rollback rename fail.
                    fs::create_dir(&occupied).unwrap();
                    fs::write(occupied.join("blocking"), b"unchanged").unwrap();
                    return Some(io::ErrorKind::Other);
                }
            }
        }
        if matches!(cut, Interrupted::FailedRollback)
            && matches!(op, NativeOp::Rename(_, from, to) if *to == occupied && from == &parent.join("Account"))
        {
            return Some(io::ErrorKind::Other);
        }
        None
    });
    match cut {
        Interrupted::Exit => {
            let exited =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| host.open_next(&path)))
                    .err()
                    .expect("the process stopped before syncing the parent");
            assert_eq!(
                exited.downcast_ref::<&str>().copied(),
                Some("exit before the ancestor's parent sync")
            );
        }
        Interrupted::FailedRollback | Interrupted::OccupiedStage => {
            assert!(matches!(
                host.open_next(&path),
                Err(Refusal::HostFailure(_))
            ));
        }
    }
    assert!(ancestor.join(ANCESTOR_PENDING).is_file());
    assert!(!path.parent().unwrap().exists());
    let interrupted = take(&host);
    if matches!(cut, Interrupted::FailedRollback) {
        assert!(interrupted.iter().any(
            |op| matches!(op, NativeOp::Rename(_, from, to) if *from == ancestor && *to == staged)
        ));
        assert_eq!(host.medium.borrow().name_failures, 0);
    }
    // Drop an exit seed that cannot recur. Faulted calls retry with the same directory.
    if matches!(cut, Interrupted::Exit) {
        host.fault.borrow_mut().take();
    }
    let (mut handle, _) = host.open_next(&path).unwrap();
    let retry = take(&host);
    let publication: Vec<_> = retry
        .iter()
        .filter(|op| match op {
            NativeOp::Rename(_, from, to) => *from == ancestor || *to == ancestor,
            NativeOp::Directory(dir) => dir == root.path(),
            NativeOp::Mkdir(dir) => dir.starts_with(&ancestor),
            _ => false,
        })
        .collect();
    assert!(
        matches!(
            publication.as_slice(),
            [
                NativeOp::Rename(_, from, to),
                NativeOp::Rename(_, back, published),
                NativeOp::Directory(parent),
                NativeOp::Mkdir(child),
                ..
            ] if *from == ancestor && to == back && *published == ancestor
                && parent == root.path() && child.starts_with(&ancestor)
        ),
        "{publication:?}"
    );
    let batch = Batch::new([Operation::Put(b"note".to_vec(), b"kept".to_vec())]).unwrap();
    handle.commit(&batch, Durability::Strict).unwrap();
    let commit = take(&host);
    assert!(!ancestor.join(ANCESTOR_PENDING).exists());
    if matches!(cut, Interrupted::OccupiedStage) {
        assert_eq!(fs::read(staged.join("blocking")).unwrap(), b"unchanged");
    } else {
        assert!(!staged.exists());
    }

    let synced_parent = retry
        .iter()
        .position(|op| matches!(op, NativeOp::Directory(dir) if dir == root.path()))
        .unwrap();
    for sync_only in [false, true] {
        let mut model = base.model();
        for op in &interrupted {
            match op {
                NativeOp::Directory(dir) if dir == root.path() => (),
                NativeOp::Rename(_, from, to) if *from == ancestor && *to == staged => (),
                op => model.step(op),
            }
        }
        let mut visible_pending = 0;
        model.images(root.path(), |image| {
            if image.contains_key("Account/") {
                assert!(image.contains_key(&format!("Account/{ANCESTOR_PENDING}")));
                assert!(!image.contains_key("Account/nested/"));
                visible_pending += 1;
            }
        });
        assert!(
            visible_pending > 0,
            "the cut model includes the published name"
        );
        // No parent writeback is promised when the attempt exits or the sync fails.
        model.lose_directory(root.path());
        let retry = if sync_only {
            &retry[synced_parent..]
        } else {
            &retry
        };
        for op in retry.iter().chain(&commit) {
            model.step(op);
        }
        let mut images = 0;
        model.images(root.path(), |image| {
            images += 1;
            if sync_only {
                assert!(
                    !image.contains_key("Account/"),
                    "the seed kept the unsynced ancestor"
                );
            } else {
                let restored = materialize(&image);
                let reopened = NativeDirectory::new(1, Default::default());
                let (handle, _) = reopened
                    .open_next(&restored.path().join("Account/nested/Origin"))
                    .unwrap();
                assert_eq!(handle.get(b"note").unwrap().as_deref(), Some(&b"kept"[..]));
            }
        });
        assert!(images > 0);
        println!("{cut:?}, parent sync only {sync_only}: {images} cut images");
    }
}

#[test]
fn process_exit_between_ancestor_rename_and_sync_is_recovered() {
    const EXIT_ROOT: &str = "EXACT_ANCESTOR_EXIT_ROOT";
    const EXIT_AFTER_RENAME: i32 = 73;
    if let Some(root) = std::env::var_os(EXIT_ROOT).map(PathBuf::from) {
        let path = root.join("Account/nested/Origin");
        let host = NativeDirectory::new(1, Default::default());
        host.names().inject(move |op| {
            if matches!(op, exact_store_faults::NativeOp::Directory(dir) if *dir == root) {
                std::process::exit(EXIT_AFTER_RENAME);
            }
            None
        });
        host.open_next(&path).unwrap();
        panic!("the process should have exited at its first parent sync");
    }

    let root = temporary_root();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "native::account_tests::process_exit_between_ancestor_rename_and_sync_is_recovered",
        ])
        .env(EXIT_ROOT, root.path())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(EXIT_AFTER_RENAME));
    let account = root.path().join("Account");
    assert!(account.join(ANCESTOR_PENDING).is_file());
    assert!(!account.join("nested").exists());
    let host = NativeDirectory::new(1, Default::default());
    let (handle, _) = host.open_next(&account.join("nested/Origin")).unwrap();
    host.close(handle).unwrap();
    assert!(!account.join(ANCESTOR_PENDING).exists());

    interrupted_ancestor(Interrupted::Exit);
}

#[test]
fn a_failed_ancestor_sync_and_rollback_are_recovered() {
    interrupted_ancestor(Interrupted::FailedRollback);
}

#[test]
fn ancestor_recovery_preserves_an_occupied_staging_name() {
    interrupted_ancestor(Interrupted::OccupiedStage);
}

#[test]
fn a_foreign_ancestor_marker_is_preserved_in_place() {
    use exact_store_faults::NativeOp;
    use std::os::unix::fs::symlink;

    // A foreign `kind` at `name` in a present ancestor, marked for publication with
    // `marked`: refused by name, with no name moved or removed and nothing created.
    let refuses = |name: &str, kind: &str, marked: bool, prepare: Prepare| {
        let root = temporary_root();
        let parent = root.path().join("Account");
        let marker = parent.join(name);
        fs::create_dir(&parent).unwrap();
        match kind {
            "file" => fs::write(&marker, b"other-native-ancestor-v1\n").unwrap(),
            "directory" => fs::create_dir(&marker).unwrap(),
            _ => {
                fs::write(root.path().join("foreign"), b"exact-native-ancestor-v1\n").unwrap();
                symlink("../foreign", &marker).unwrap();
            }
        }
        let host = NativeDirectory::new(1, Default::default());
        if marked {
            mark_publication(&parent, &mut host.names()).unwrap();
            super::clean_tests::take(&host);
        }
        let result = prepare(&host, &parent.join("Origin"));
        let trace = super::clean_tests::take(&host);
        if !matches!(&result, Err(Refusal::CannotRecover(why)) if why.contains(name)) {
            return Err(format!("not refused by name: {result:?}"));
        }
        assert!(trace
            .iter()
            .all(|op| !matches!(op, NativeOp::Rename(..) | NativeOp::Unlink(_))));
        assert!(!parent.join("Origin").exists());
        match kind {
            "file" => assert_eq!(fs::read(&marker).unwrap(), b"other-native-ancestor-v1\n"),
            "directory" => assert!(marker.is_dir()),
            _ => assert_eq!(fs::read_link(&marker).unwrap(), Path::new("../foreign")),
        }
        Ok(())
    };
    let opened: Prepare = |host, path| host.open_next(path).map(drop);
    let prepared: Prepare = NativeDirectory::prepare_parent;
    for kind in ["file", "directory", "symlink"] {
        refuses(ANCESTOR_PENDING, kind, false, opened).unwrap();
        refuses(ANCESTOR_PUBLISHED, kind, false, prepared).unwrap();
        refuses(ANCESTOR_PUBLISHED, kind, true, opened).unwrap();
        // Seed: a witness taken by its name alone.
        let seeded = refuses(ANCESTOR_PUBLISHED, kind, false, witness_by_name);
        assert_eq!(seeded.unwrap_err(), "not refused by name: Ok(())");
    }
    // Seed: a marked ancestor whose marker replaces the witness's name unchecked.
    let seeded = refuses(ANCESTOR_PUBLISHED, "file", true, witness_unchecked);
    assert_eq!(seeded.unwrap_err(), "not refused by name: Ok(())");
}

/// Seed: a marked ancestor's marker is renamed to the witness's name without a check.
fn witness_unchecked(host: &NativeDirectory, path: &Path) -> Result<(), Refusal> {
    let parent = Lease::parent(path).to_owned();
    let mut names = host.names();
    let witness = parent.join(ANCESTOR_PUBLISHED);
    names
        .rename(&parent.join(ANCESTOR_PENDING), &witness)
        .map_err(host_error)
}

/// Seed: a present ancestor holding any entry at the witness's name is taken as published.
fn witness_by_name(host: &NativeDirectory, path: &Path) -> Result<(), Refusal> {
    let parent = Lease::parent(path);
    if parent.join(ANCESTOR_PUBLISHED).symlink_metadata().is_ok() {
        return Ok(());
    }
    host.prepare_parent(path)
}

#[test]
fn child_creation_recovers_a_partition_left_pending_by_a_failed_parent_sync() {
    use exact_store_faults::NativeOp;

    for explicit in [false, true] {
        let root = temporary_root();
        let parent = root.path().join("Account");
        let containing = root.path().to_owned();
        let host = NativeDirectory::new(1, Default::default());
        host.names().inject(move |op| {
            matches!(op, NativeOp::Directory(dir) if *dir == containing)
                .then_some(io::ErrorKind::Interrupted)
        });
        assert!(matches!(
            host.open_next(&parent),
            Err(Refusal::HostFailure(_))
        ));
        assert!(parent.join(ANCESTOR_PENDING).is_file());
        let child = parent.join("Origin");
        assert!(!child.exists());
        super::clean_tests::take(&host);
        let handle = if explicit {
            host.create(&child, 0, 1).unwrap()
        } else {
            host.open_next(&child).unwrap().0
        };
        let trace = super::clean_tests::take(&host);
        let synced = trace
            .iter()
            .position(|op| matches!(op, NativeOp::Directory(dir) if dir == root.path()))
            .unwrap();
        let created = trace
            .iter()
            .position(
                |op| matches!(op, NativeOp::Mkdir(dir) if dir == &parent.join("Origin.stage")),
            )
            .unwrap();
        assert!(synced < created, "{trace:?}");
        host.close(handle).unwrap();
        assert!(!parent.join(ANCESTOR_PENDING).exists());
        assert!(child.join("selector").is_file());
    }
}

#[test]
fn explicit_child_creation_recovers_an_interrupted_ancestor() {
    use exact_store_faults::NativeOp;

    let root = temporary_root();
    let parent = root.path().join("Account");
    let child = parent.join("Origin");
    let containing = root.path().to_owned();
    let host = NativeDirectory::new(1, Default::default());
    host.names().inject(move |op| {
        if matches!(op, NativeOp::Directory(dir) if *dir == containing) {
            panic!("exit before syncing the ancestor's parent");
        }
        None
    });
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| host.open_next(&child))).is_err()
    );
    assert!(parent.join(ANCESTOR_PENDING).is_file());
    assert!(!child.exists());

    let host = NativeDirectory::new(1, Default::default());
    let handle = host.create(&child, 0, 9).unwrap();
    let trace = super::clean_tests::take(&host);
    let synced = trace
        .iter()
        .position(|op| matches!(op, NativeOp::Directory(dir) if dir == root.path()))
        .unwrap();
    let created = trace
        .iter()
        .position(|op| matches!(op, NativeOp::Mkdir(dir) if dir == &parent.join("Origin.stage")))
        .unwrap();
    assert!(synced < created, "{trace:?}");
    assert!(!parent.join(ANCESTOR_PENDING).exists());
    host.close(handle).unwrap();
}

#[test]
fn an_alias_recovers_under_its_real_containing_directory_lease() {
    use exact_store_faults::NativeOp;
    use std::os::unix::fs::symlink;

    let root = temporary_root();
    let parent = root.path().join("real/Account");
    fs::create_dir(parent.parent().unwrap()).unwrap();
    let host = NativeDirectory::new(1, Default::default());
    let containing = parent.parent().unwrap().to_owned();
    host.names().inject(move |op| {
        if matches!(op, NativeOp::Directory(dir) if *dir == containing) {
            panic!("exit before the real parent is synced");
        }
        None
    });
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(
        || host.open_next(&parent.join("Origin"))
    ))
    .is_err());
    assert!(parent.join(ANCESTOR_PENDING).is_file());
    let host = NativeDirectory::new(1, Default::default());
    let alias = root.path().join("alias");
    symlink(&parent, &alias).unwrap();
    let locked = Lease::namespace(&parent, false).unwrap();
    assert!(matches!(
        host.open_next(&alias.join("Origin")),
        Err(Refusal::Busy)
    ));
    assert_eq!(fs::read_link(&alias).unwrap(), parent);
    assert!(parent.join(ANCESTOR_PENDING).is_file());
    assert!(!parent.join("Origin").exists());
    assert!(super::clean_tests::take(&host)
        .iter()
        .all(|op| !matches!(op, NativeOp::Rename(..) | NativeOp::Unlink(_))));
    drop(locked);
    let (handle, _) = host.open_next(&alias.join("Origin")).unwrap();
    host.close(handle).unwrap();
    assert!(!parent.join(ANCESTOR_PENDING).exists());
    assert!(parent.join("Origin/selector").is_file());
}

#[test]
fn creating_a_partition_resolves_parent_components_through_the_filesystem() {
    let root = temporary_root();
    let host = NativeDirectory::new(1, Default::default());
    let child = root.path().join("new/../Origin");
    let (handle, _) = host.open_next(&child).unwrap();
    assert!(root.path().join("new").is_dir());
    assert!(root.path().join("Origin/selector").is_file());
    host.close(handle).unwrap();

    let other = root.path().join("other/target");
    fs::create_dir_all(&other).unwrap();
    std::os::unix::fs::symlink(&other, root.path().join("alias")).unwrap();
    let (handle, _) = host
        .open_next(&root.path().join("alias/../Linked"))
        .unwrap();
    host.close(handle).unwrap();
    assert!(root.path().join("other/Linked/selector").is_file());
    assert!(!root.path().join("Linked").exists());
}

#[test]
fn retry_reinstalls_the_marker_before_moving_a_populated_ancestor() {
    use super::{clean_tests::take, cuts_tests::Base, explore_tests::materialize};
    use exact_store_faults::NativeOp;

    let root = temporary_root();
    let parent = root.path().join("Account");
    let recovery = root.path().join("Account.stage.stage");
    fs::create_dir(&parent).unwrap();
    fs::write(parent.join("kept"), b"kept").unwrap();
    fs::create_dir(root.path().join("Account.stage")).unwrap();
    let mut model = Base::take(root.path().to_owned()).model();
    let host = NativeDirectory::new(1, Default::default());
    let fail = parent.clone();
    host.names().inject(move |op| {
        matches!(op, NativeOp::Directory(dir) if *dir == fail).then_some(io::ErrorKind::Interrupted)
    });
    let child = parent.join("Origin");
    assert!(matches!(
        host.open_next(&parent),
        Err(Refusal::HostFailure(_))
    ));
    assert!(parent.join(ANCESTOR_PENDING).is_file());
    assert!(!child.exists());
    for op in take(&host) {
        if matches!(&op, NativeOp::Directory(dir) if *dir == parent) {
            model.lose_directory(&parent);
        } else {
            model.step(&op);
        }
    }

    let (handle, _) = host.open_next(&child).unwrap();
    host.close(handle).unwrap();
    let mut moved = false;
    for op in take(&host) {
        model.step(&op);
        if matches!(op, NativeOp::Rename(_, from, to) if from == parent && to == recovery) {
            moved = true;
            break;
        }
    }
    assert!(
        moved,
        "the populated ancestor was moved to the recovery name"
    );
    let mut cuts = 0;
    model.images(root.path(), |image| {
        if let Some(kept) = image.get("Account.stage.stage/kept") {
            cuts += 1;
            assert_eq!(kept, b"kept");
            assert_eq!(
                image
                    .get(&format!("Account.stage.stage/{ANCESTOR_PENDING}"))
                    .map(Vec::as_slice),
                Some(&b"exact-native-ancestor-v1\n"[..]),
                "a populated directory at the recovery name needs its marker"
            );
            let restored = materialize(&image);
            let host = NativeDirectory::new(1, Default::default());
            let parent = restored.path().join("Account");
            let (handle, _) = host.open_next(&parent.join("Origin")).unwrap();
            host.close(handle).unwrap();
            assert_eq!(fs::read(parent.join("kept")).unwrap(), b"kept");
        }
    });
    assert!(cuts > 0);
}

#[test]
fn existing_child_recovers_its_pending_parent_before_opening() {
    let root = temporary_root();
    let parent = root.path().join("Account");
    let child = parent.join("Origin");
    let host = NativeDirectory::new(1, Default::default());
    let (mut handle, _) = host.open_next(&child).unwrap();
    let batch = Batch::new([exact_store_api::Operation::Put(
        b"note".to_vec(),
        b"kept".to_vec(),
    )])
    .unwrap();
    handle.commit(&batch, Durability::Strict).unwrap();
    host.close(handle).unwrap();

    let mut names = host.names();
    assert!(mark_publication(&parent, &mut names).unwrap());
    super::clean_tests::take(&host);
    let (handle, _) = host.open_next(&child).unwrap();
    assert_eq!(handle.get(b"note").unwrap().as_deref(), Some(&b"kept"[..]));
    assert!(!parent.join(ANCESTOR_PENDING).exists());
    assert!(super::clean_tests::take(&host).iter().any(|op| {
        matches!(op, exact_store_faults::NativeOp::Directory(dir) if dir == root.path())
    }));
    host.close(handle).unwrap();
}

#[test]
fn an_alias_to_a_descendant_cannot_hide_a_pending_ancestor() {
    let root = temporary_root();
    let parent = root.path().join("Account");
    let nested = parent.join("nested");
    fs::create_dir_all(&nested).unwrap();
    let alias = root.path().join("alias");
    std::os::unix::fs::symlink(&nested, &alias).unwrap();
    let host = NativeDirectory::new(1, Default::default());
    mark_publication(&parent, &mut host.names()).unwrap();

    let (handle, _) = host.open_next(&alias.join("Origin")).unwrap();
    host.close(handle).unwrap();
    assert!(!parent.join(ANCESTOR_PENDING).exists());
    assert_eq!(fs::read_link(&alias).unwrap(), nested);
    assert!(nested.join("Origin/selector").is_file());
}

#[test]
fn an_empty_partition_can_be_initialized_through_its_symlink() {
    for explicit in [false, true] {
        let root = temporary_root();
        let target = root.path().join("real/Origin");
        fs::create_dir_all(&target).unwrap();
        let alias = root.path().join("alias");
        std::os::unix::fs::symlink(&target, &alias).unwrap();
        let host = NativeDirectory::new(1, Default::default());
        let handle = if explicit {
            host.create(&alias, 0, 1).unwrap()
        } else {
            host.open_next(&alias).unwrap().0
        };
        host.close(handle).unwrap();
        assert_eq!(fs::read_link(&alias).unwrap(), target);
        assert!(target.join("selector").is_file());
    }
}

#[test]
fn an_unused_foreign_alternate_stage_does_not_block_creation() {
    use exact_store_faults::NativeOp;

    let root = temporary_root();
    let alternate = root.path().join("Account.stage.stage");
    fs::create_dir(&alternate).unwrap();
    let marker = alternate.join(ANCESTOR_PENDING);
    fs::write(&marker, b"exact-native-ancestor-v1\n").unwrap();
    let child = root.path().join("Account/Origin");
    let host = NativeDirectory::new(1, Default::default());
    let unreadable = marker.clone();
    host.names().inject(move |op| {
        matches!(op, NativeOp::Read(path) if *path == unreadable)
            .then_some(io::ErrorKind::Interrupted)
    });
    let refused = host.open_next(&child).err();
    assert!(
        matches!(refused, Some(Refusal::HostFailure(_))),
        "{refused:?}"
    );
    assert!(!child.parent().unwrap().exists());
    assert_eq!(fs::read(&marker).unwrap(), b"exact-native-ancestor-v1\n");

    fs::write(&marker, b"other-native-ancestor-v1\n").unwrap();
    let (handle, _) = host.open_next(&child).unwrap();
    host.close(handle).unwrap();
    assert!(child.join("selector").is_file());
    assert_eq!(fs::read(&marker).unwrap(), b"other-native-ancestor-v1\n");
    assert!(!root.path().join("Account.stage").exists());
}

#[test]
fn a_long_missing_ancestor_can_be_published() {
    let root = temporary_root();
    let child = root.path().join("a".repeat(250)).join("Origin");
    let host = NativeDirectory::new(1, Default::default());
    let (handle, _) = host.open_next(&child).unwrap();
    host.close(handle).unwrap();
    assert!(child.join("selector").is_file());
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);

    let parent = child.parent().unwrap();
    let occupied = staging(parent).unwrap();
    fs::create_dir(&occupied).unwrap();
    fs::write(occupied.join("kept"), b"kept").unwrap();
    mark_publication(parent, &mut host.names()).unwrap();
    let (handle, _) = host.open_next(&child).unwrap();
    host.close(handle).unwrap();
    assert!(child.join("selector").is_file());
    assert!(!parent.join(ANCESTOR_PENDING).exists());
    assert_eq!(fs::read(occupied.join("kept")).unwrap(), b"kept");
}

#[test]
fn preparing_an_existing_session_parent_recovers_a_failed_sync_before_creating_data() {
    use exact_store_faults::NativeOp;

    let root = temporary_root();
    let parent = root.path().join(".exact");
    let data = parent.join("data");
    fs::create_dir_all(parent.join("session")).unwrap();
    fs::write(parent.join("session/kept"), b"kept").unwrap();
    let host = NativeDirectory::new(1, Default::default());
    let containing = root.path().to_owned();
    host.names().inject(move |op| {
        matches!(op, NativeOp::Directory(dir) if *dir == containing)
            .then_some(io::ErrorKind::Interrupted)
    });
    assert!(matches!(
        host.prepare_parent(&data),
        Err(Refusal::HostFailure(_))
    ));
    let staged = staging(&parent).unwrap();
    assert!(!parent.exists());
    assert!(verified_marker(&staged, &mut host.names()).unwrap());
    assert_eq!(fs::read(staged.join("session/kept")).unwrap(), b"kept");

    super::clean_tests::take(&host);
    host.prepare_parent(&data).unwrap();
    let (handle, _) = host.open_next(&data).unwrap();
    host.close(handle).unwrap();
    let trace = super::clean_tests::take(&host);
    let synced = trace
        .iter()
        .position(|op| matches!(op, NativeOp::Directory(dir) if dir == root.path()))
        .unwrap();
    let made = trace
        .iter()
        .position(|op| matches!(op, NativeOp::Mkdir(dir) if dir == &parent.join("data.stage")))
        .unwrap();
    assert!(synced < made, "{trace:?}");
    assert_eq!(fs::read(parent.join("session/kept")).unwrap(), b"kept");
    assert!(!parent.join(ANCESTOR_PENDING).exists());
    assert!(data.join("selector").is_file());
}

#[test]
fn preparation_preserves_a_marked_stage_beside_a_plain_sessions_directory() {
    let root = temporary_root();
    let parent = root.path().join(".exact");
    let staged = root.path().join(".exact.stage");
    fs::create_dir_all(parent.join("session")).unwrap();
    fs::create_dir(&staged).unwrap();
    fs::write(staged.join("kept"), b"kept").unwrap();
    let host = NativeDirectory::new(1, Default::default());
    mark_publication(&staged, &mut host.names()).unwrap();

    let data = parent.join("data");
    let refused = host.prepare_parent(&data);
    assert!(
        matches!(refused, Err(Refusal::CannotRecover(_))),
        "{refused:?}"
    );
    assert!(parent.join("session").is_dir());
    assert!(!data.exists());
    assert!(!parent.join(ANCESTOR_PENDING).exists());
    assert_eq!(fs::read(staged.join("kept")).unwrap(), b"kept");
    assert!(staged.join(ANCESTOR_PENDING).is_file());
}

/// How a plain session's `.exact` meets the origin's preparation.
#[derive(Clone, Copy, PartialEq)]
enum Arrival {
    /// Made before, its entry left cached and unmarked by a failed sync of the app's directory.
    Stuck,
    /// As `Stuck`, and the preparation's own first sync of the app's directory fails too.
    Failing,
    /// Made without a sync after the scan found it missing and before its publication.
    Racing,
    /// As `Racing`, its entry then left cached and unmarked by a failed sync of the app's
    /// directory.
    RacingStuck,
}

/// A preparation of the origin's data path.
type Prepare = fn(&NativeDirectory, &Path) -> Result<(), Refusal>;

/// Seed: an existing directory is marked from beside it, the app's directory synced and the
/// marker cleared, with the directory's own entry never changed.
fn marked_beside(host: &NativeDirectory, data: &Path) -> Result<(), Refusal> {
    let parent = Lease::parent(data);
    let mut names = host.names();
    mark_publication(parent, &mut names)?;
    names.directory(Lease::parent(parent)).map_err(host_error)?;
    clear_publication(parent, &mut names)
}

/// Seed: an ancestor the scan found missing and its publication finds present without a
/// marker is synced into its containing directory where it is, with no other check.
fn synced_in_place(host: &NativeDirectory, data: &Path) -> Result<(), Refusal> {
    let parent = Lease::parent(data);
    let mut names = host.names();
    let missing = !names.exists(parent).map_err(host_error)?;
    if missing && names.exists(parent).map_err(host_error)? && !verified_marker(parent, &mut names)?
    {
        return names.directory(Lease::parent(parent)).map_err(host_error);
    }
    host.prepare_parent(data)
}

/// The cut model of a plain session's `.exact`, holding `session/kept` synced inside it and
/// meeting the preparation as `arrival` says; then the origin creates `.exact/data`, a
/// strict commit is acknowledged and the power is cut. Answers the number of cut images,
/// each of which kept `.exact`, the session's file and the commit, with the file operations;
/// or what a cut, or the failed preparation, lost.
///
/// The model writes an entry a failed directory sync left only at a later change to that
/// entry's own name (LLP 1172.026.004.002.001 §5).
fn unmarked_parent(
    prepare: Prepare,
    arrival: Arrival,
) -> Result<(usize, Vec<exact_store_faults::NativeOp>), String> {
    use exact_store_faults::NativeOp;
    use std::{cell::Cell, os::unix::fs::MetadataExt, rc::Rc};

    let root = temporary_root();
    let app = root.path().join("app");
    fs::create_dir(&app).unwrap();
    let mut m = super::cuts_tests::Base::take(root.path().to_owned()).model();
    let parent = app.join(".exact");
    let (data, kept) = (parent.join("data"), parent.join("session/kept"));
    let session = {
        let (parent, kept) = (parent.clone(), kept.clone());
        move || -> Vec<NativeOp> {
            fs::create_dir_all(kept.parent().unwrap()).unwrap();
            fs::write(&kept, b"kept").unwrap();
            let inode = fs::metadata(&kept).unwrap().ino();
            vec![
                NativeOp::Mkdir(parent.clone()),
                NativeOp::Mkdir(parent.join("session")),
                NativeOp::Create(inode, kept.clone()),
                NativeOp::Write(inode, 0, b"kept".to_vec()),
                NativeOp::Sync(inode),
                NativeOp::Directory(parent.join("session")),
                NativeOp::Directory(parent.clone()),
            ]
        }
    };
    let host = NativeDirectory::new(7, Default::default());
    let failed = Rc::new(Cell::new(None));
    let racing = matches!(arrival, Arrival::Racing | Arrival::RacingStuck);
    if racing {
        let (made, mut looks, parent) = (Rc::new(Cell::new(None)), 0, parent.clone());
        let ops = made.clone();
        let mut session = Some(session);
        host.names().inject(move |op| {
            looks += usize::from(matches!(op, NativeOp::Exists(path) if *path == parent));
            if let Some(session) = session.take_if(|_| looks == 2) {
                ops.set(Some(session()));
            }
            None
        });
        prepare(&host, &data).map_err(|e| format!("the preparation refused: {e:?}"))?;
        let Some(ops) = made.take() else {
            return Err("the scan and the publication did not both look for .exact".into());
        };
        ops.iter().for_each(|op| m.step(op));
    } else {
        session().iter().for_each(|op| m.step(op));
    }
    if arrival != Arrival::Racing {
        m.lose_directory(&app);
    }
    if arrival == Arrival::Failing {
        let (at, mut seen, app) = (failed.clone(), 0, app.clone());
        host.names().inject(move |op| {
            seen += 1;
            let fail = matches!(op, NativeOp::Directory(dir) if *dir == app);
            if fail {
                at.set(Some(seen - 1));
            }
            fail.then_some(io::ErrorKind::Other)
        });
        if prepare(&host, &data).is_ok() {
            return Err("the failed sync did not refuse the preparation".into());
        }
        let staged = staging(&parent).unwrap();
        let marked = verified_marker(&staged, &mut host.names());
        if parent.exists() || !matches!(marked, Ok(true)) {
            return Err("the failed preparation left .exact at its final name".into());
        }
        if fs::read(staged.join("session/kept")).ok().as_deref() != Some(&b"kept"[..]) {
            return Err("the failed preparation lost the session's file".into());
        }
    }
    if !racing {
        prepare(&host, &data).map_err(|e| format!("the preparation refused: {e:?}"))?;
    }
    let (mut handle, _) = host
        .open_next(&data)
        .map_err(|e| format!("the origin's open refused: {e:?}"))?;
    let note = exact_store_api::Operation::Put(b"note".to_vec(), b"kept".to_vec());
    handle
        .commit(&Batch::new([note]).unwrap(), Durability::Strict)
        .map_err(|e| format!("the commit refused: {e:?}"))?;
    let trace = super::clean_tests::take(&host);
    for (i, op) in trace.iter().enumerate() {
        match op {
            NativeOp::Directory(dir) if Some(i) == failed.get() => m.lose_directory(dir),
            op => m.step(op),
        }
    }
    let (mut images, mut lost) = (0, None);
    m.images(root.path(), |image| {
        images += 1;
        let kept = image.get("app/.exact/session/kept").map(Vec::as_slice);
        let what = if !image.contains_key("app/.exact/") {
            Some(".exact")
        } else if kept != Some(&b"kept"[..]) {
            Some("the session's file")
        } else {
            let copy = super::explore_tests::materialize(&image);
            let host = NativeDirectory::new(7, Default::default());
            let opened = host.open(&copy.path().join("app/.exact/data"), 2);
            match opened.map(|handle| handle.get(b"note")) {
                Ok(Ok(Some(value))) if value == b"kept" => None,
                _ => Some("the commit"),
            }
        };
        if let Some(what) = what {
            lost.get_or_insert(format!("a cut lost {what}"));
        }
    });
    drop(handle);
    lost.map_or(Ok((images, trace)), Err)
}

/// Asserts that `trace` moves `.exact` away and back under its marker and syncs the app's
/// directory before the marker becomes the published witness.
fn assert_rewritten(trace: &[exact_store_faults::NativeOp]) {
    use exact_store_faults::NativeOp;

    let root = trace
        .iter()
        .find_map(|op| match op {
            NativeOp::Rename(_, from, _) if from.ends_with(".exact") => from.parent(),
            _ => None,
        })
        .unwrap_or_else(|| panic!(".exact is never moved: {trace:?}"))
        .to_owned();
    let (parent, staged) = (root.join(".exact"), root.join(".exact.stage"));
    let (marker, witness) = (
        parent.join(ANCESTOR_PENDING),
        parent.join(ANCESTOR_PUBLISHED),
    );
    let at = |wanted: &dyn Fn(&NativeOp) -> bool| trace.iter().position(wanted).unwrap();
    let marked = at(&|op| matches!(op, NativeOp::Rename(_, _, to) if *to == marker));
    let away = at(&|op| matches!(op, NativeOp::Rename(_, f, t) if *f == parent && *t == staged));
    let back = at(&|op| matches!(op, NativeOp::Rename(_, f, t) if *f == staged && *t == parent));
    let synced = at(&|op| matches!(op, NativeOp::Directory(dir) if *dir == root));
    let witnessed =
        at(&|op| matches!(op, NativeOp::Rename(_, f, t) if *f == marker && *t == witness));
    assert!(
        marked < away && away < back && back < synced && synced < witnessed,
        "{trace:?}"
    );
}

/// A plain session's `.exact` whose entry a failed sync left cached: preparation moves it
/// away and back under its marker before syncing the app's directory, and replaces the
/// marker with the witness after; every cut keeps it, its session's file and the origin's
/// acknowledged commit. A seeded preparation that marks it from beside it loses `.exact` at
/// a cut.
#[test]
fn preparation_rewrites_an_existing_unmarked_parents_own_entry() {
    let (images, trace) = unmarked_parent(NativeDirectory::prepare_parent, Arrival::Stuck).unwrap();
    assert_rewritten(&trace);
    let seeded = unmarked_parent(marked_beside, Arrival::Stuck).unwrap_err();
    assert_eq!(seeded, "a cut lost .exact");
    println!("{images} cut images kept .exact, its file and the commit; seed: {seeded}");
}

/// The same, with the preparation's own sync of the app's directory failing: `.exact` waits
/// at its staging name with its marker, and the next preparation publishes it from there.
/// The seeded preparation leaves it at its final name.
#[test]
fn a_failed_preparation_leaves_the_parent_staged_for_recovery() {
    let (images, trace) =
        unmarked_parent(NativeDirectory::prepare_parent, Arrival::Failing).unwrap();
    assert_rewritten(&trace);
    let seeded = unmarked_parent(marked_beside, Arrival::Failing).unwrap_err();
    assert_eq!(
        seeded,
        "the failed preparation left .exact at its final name"
    );
    println!("{images} cut images kept .exact, its file and the commit; seed: {seeded}");
}

/// A pending ancestor the scan found missing and a plain session made, unsynced, before its
/// publication is moved away and back like a present one, whether or not a failed sync of
/// the app's directory then left its entry cached; every cut keeps it. A seeded publication
/// that syncs the app's directory and leaves it in place loses it at a cut after the failed
/// sync.
#[test]
fn an_ancestor_made_during_publication_is_rewritten() {
    for arrival in [Arrival::Racing, Arrival::RacingStuck] {
        let (images, trace) = unmarked_parent(NativeDirectory::prepare_parent, arrival).unwrap();
        assert_rewritten(&trace);
        println!("{images} cut images kept .exact, its file and the commit");
    }
    let seeded = unmarked_parent(synced_in_place, Arrival::RacingStuck).unwrap_err();
    assert_eq!(seeded, "a cut lost .exact");
    println!("seed: {seeded}");
}

/// A pending `.exact` the scan found missing, made by a plain session before its publication
/// while a marked staged `.exact` waits beside it, is refused with `CannotRecover`, and
/// neither directory changes; nothing is created. A seeded publication that syncs the new
/// directory in place is not refused.
#[test]
fn a_directory_made_beside_a_marked_stage_during_publication_is_refused() {
    use exact_store_faults::NativeOp;

    let refuses = |prepare: Prepare| -> Result<(), String> {
        let root = temporary_root();
        let parent = root.path().join(".exact");
        let staged = staging(&parent).unwrap();
        fs::create_dir(&staged).unwrap();
        fs::write(staged.join("kept"), b"kept").unwrap();
        let host = NativeDirectory::new(1, Default::default());
        mark_publication(&staged, &mut host.names()).unwrap();
        super::clean_tests::take(&host);
        let (made, mut looks) = (parent.clone(), 0);
        host.names().inject(move |op| {
            looks += usize::from(matches!(op, NativeOp::Exists(path) if *path == made));
            if looks == 2 && !made.exists() {
                fs::create_dir_all(made.join("session")).unwrap();
            }
            None
        });
        let refused = prepare(&host, &parent.join("data"));
        let trace = super::clean_tests::take(&host);
        if !parent.join("session").is_dir() {
            return Err("the plain session's directory was not made during publication".into());
        }
        let hidden = "a marked staging directory is hidden";
        if !matches!(&refused, Err(Refusal::CannotRecover(why)) if why.starts_with(hidden)) {
            return Err(format!("the preparation was not refused: {refused:?}"));
        }
        if trace.iter().any(NativeOp::changes) {
            return Err(format!("the refusal changed a name: {trace:?}"));
        }
        let names = |dir: &Path| {
            let mut names: Vec<_> = fs::read_dir(dir)
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            names.sort();
            names
        };
        assert_eq!(names(&parent), ["session"]);
        assert_eq!(names(&staged), [ANCESTOR_PENDING, "kept"]);
        assert_eq!(fs::read(staged.join("kept")).unwrap(), b"kept");
        assert!(verified_marker(&staged, &mut host.names()).unwrap());
        Ok(())
    };
    refuses(NativeDirectory::prepare_parent).unwrap();
    let seeded = refuses(synced_in_place).unwrap_err();
    assert_eq!(seeded, "the preparation was not refused: Ok(())");
}

/// Seed: an unmarked `.exact` is moved through the ordinary staging name, held or not.
fn through_ordinary_stage(host: &NativeDirectory, data: &Path) -> Result<(), Refusal> {
    let parent = Lease::parent(data).to_owned();
    let staged = staging(&parent)?;
    let mut names = host.names();
    mark_publication(&parent, &mut names)?;
    names.rename(&parent, &staged).map_err(host_error)?;
    names.rename(&staged, &parent).map_err(host_error)?;
    names
        .directory(Lease::parent(&parent))
        .map_err(host_error)?;
    clear_publication(&parent, &mut names)
}

/// Seed: `.exact` is marked before its staging names are checked.
fn marked_before_its_names(host: &NativeDirectory, data: &Path) -> Result<(), Refusal> {
    mark_publication(Lease::parent(data), &mut host.names())?;
    host.prepare_parent(data)
}

/// A plain session's `.exact`, with the ordinary staging name held by a directory under a
/// foreign marker and, with `both`, the alternate held by an empty directory, prepared by
/// `prepare`; with `failing`, its first sync of the app's directory fails and the origin's
/// preparation follows. Answers the first thing that is not as
/// [`preparation_moves_an_unmarked_parent_through_the_free_staging_name`] says.
fn free_stage(prepare: Prepare, failing: bool, both: bool) -> Result<(), String> {
    use exact_store_faults::NativeOp;

    let foreign = &b"other-native-ancestor-v1\n"[..];
    let root = temporary_root();
    let parent = root.path().join(".exact");
    fs::create_dir_all(parent.join("session")).unwrap();
    fs::write(parent.join("session/kept"), b"kept").unwrap();
    let occupied = staging(&parent).unwrap();
    fs::create_dir(&occupied).unwrap();
    fs::write(occupied.join(ANCESTOR_PENDING), foreign).unwrap();
    let alternate = super::publication::stage(&parent, ".stage.stage").unwrap();
    if both {
        fs::create_dir(&alternate).unwrap();
    }
    let data = parent.join("data");
    let host = NativeDirectory::new(1, Default::default());
    let kept = |dir: &Path| fs::read(dir.join("session/kept")).is_ok_and(|b| b == b"kept");
    let occupant = || {
        fs::read(occupied.join(ANCESTOR_PENDING)).is_ok_and(|b| b == foreign)
            && fs::read_dir(&occupied).unwrap().count() == 1
    };
    if failing {
        let containing = root.path().to_owned();
        host.names().inject(move |op| {
            matches!(op, NativeOp::Directory(dir) if *dir == containing)
                .then_some(io::ErrorKind::Interrupted)
        });
    }
    let refused = prepare(&host, &data);
    let trace = super::clean_tests::take(&host);
    if both {
        if !matches!(refused, Err(Refusal::CannotRecover(_))) {
            return Err(format!(
                "both staging names held were not refused: {refused:?}"
            ));
        }
        if trace.iter().any(NativeOp::changes) {
            return Err("the refusal changed a name".into());
        }
        assert!(kept(&parent) && occupant());
        assert_eq!(fs::read_dir(&alternate).unwrap().count(), 0);
        return Ok(());
    }
    if failing {
        if !matches!(refused, Err(Refusal::HostFailure(_))) {
            return Err(format!("the failed sync did not refuse: {refused:?}"));
        }
        if parent.exists() || !matches!(verified_marker(&alternate, &mut host.names()), Ok(true)) {
            return Err("the failed preparation left .exact at its final name".into());
        }
        assert!(kept(&alternate));
        host.prepare_parent(&data).unwrap();
    } else if refused.is_err() {
        return Err("the preparation refused".into());
    }
    let trace = [trace, super::clean_tests::take(&host)].concat();
    let published = |op: &NativeOp| matches!(op, NativeOp::Rename(_, from, to) if *from == alternate && *to == parent);
    if !trace.iter().any(published) {
        return Err("the preparation did not move .exact through the alternate name".into());
    }
    if !occupant() {
        return Err("the occupant of the ordinary staging name changed".into());
    }
    assert!(kept(&parent));
    assert!(!parent.join(ANCESTOR_PENDING).exists());
    assert_eq!(
        fs::read(parent.join(ANCESTOR_PUBLISHED)).unwrap(),
        b"exact-native-ancestor-v1\n"
    );
    assert!(!alternate.exists());
    Ok(())
}

/// With the ordinary staging name held by a directory under a foreign marker, preparation
/// moves a plain session's `.exact` through the alternate and leaves the occupant as it was;
/// a failed sync leaves `.exact` at the alternate with its marker, and the next preparation
/// publishes it from there. With both names occupied it refuses before any change. Seeds:
/// a move through the held ordinary name is refused by the host, a failed preparation that
/// leaves `.exact` at its final name and a refusal after marking are each refused.
#[test]
fn preparation_moves_an_unmarked_parent_through_the_free_staging_name() {
    for (failing, both) in [(false, false), (true, false), (false, true)] {
        free_stage(NativeDirectory::prepare_parent, failing, both).unwrap();
    }
    let seeded = free_stage(through_ordinary_stage, false, false).unwrap_err();
    assert_eq!(seeded, "the preparation refused");
    let seeded = free_stage(marked_beside, true, false).unwrap_err();
    assert_eq!(
        seeded,
        "the failed preparation left .exact at its final name"
    );
    let seeded = free_stage(marked_before_its_names, false, true).unwrap_err();
    assert_eq!(seeded, "the refusal changed a name");
}
