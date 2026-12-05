use super::*;
#[cfg(unix)]
use crate::file::path_identity;
use crate::file::tests::private_tempdir;
use std::fs;

#[cfg(unix)]
fn private_dir(path: &Path, recursive: bool) {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(recursive)
        .create(path)
        .unwrap();
}

#[cfg(unix)]
fn open(path: impl Into<std::path::PathBuf>) -> OAuthFileStore {
    LoggedFileBackend::new(path, Default::default())
        .file_oauth_store()
        .unwrap()
}

#[cfg(unix)]
#[test]
fn clones_exclude_each_other_without_the_os_file_lock() {
    let temp = private_tempdir();
    let store = open(temp.path());
    let clone = store.clone();
    let held = store
        .lease_with(|_, _| Ok(()), Directory::open, File::sync_all)
        .unwrap();
    let started = Instant::now();
    assert!(matches!(
        clone.lease_with(|_, _| Ok(()), Directory::open, File::sync_all),
        Err(SecretError::Busy)
    ));
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    let independent_dir = private_tempdir();
    let independent = open(independent_dir.path());
    let _independent = independent
        .lease_with(|_, _| Ok(()), Directory::open, File::sync_all)
        .unwrap();
    drop(held);
    assert!(clone
        .lease_with(|_, _| Ok(()), Directory::open, File::sync_all)
        .is_ok());
}

#[cfg(unix)]
#[test]
fn seeded_moved_readiness_record_requires_flushing_the_destination_parent() {
    moved_readiness(false);
    moved_readiness(true);
}

#[cfg(unix)]
#[test]
fn seeded_reattached_directory_requires_flushing_the_same_parent() {
    let temp = private_tempdir();
    let root = temp.path();
    let store = open(root);
    let path = root.join(OAUTH_DIR);
    let moved = root.join("moved");
    let lease = store.lease().unwrap();
    lease.write_credential("session", Some("original")).unwrap();
    drop(lease);
    let marker = fs::read(path.join(LEASE_FILE)).unwrap();
    fs::rename(&path, &moved).unwrap();
    Directory::open(root).unwrap().file().sync_all().unwrap();
    fs::rename(&moved, &path).unwrap();
    let parent = path_identity(root).unwrap();
    let mut attempted = false;
    assert!(matches!(
        store.lease_with(lock_file, Directory::open, |directory| {
            if file_identity(directory)? == parent {
                attempted = true;
                return Err(io::Error::other("fixture reattachment sync failure"));
            }
            directory.sync_all()
        }),
        Err(SecretError::Io(_))
    ));
    assert!(attempted);
    assert!(fs::read(path.join(LEASE_FILE)).unwrap() == marker);
    assert_eq!(
        fs::read_to_string(path.join("session")).unwrap(),
        "original"
    );
    store
        .lease()
        .unwrap()
        .write_credential("session", Some("new"))
        .unwrap();
    assert_eq!(fs::read_to_string(path.join("session")).unwrap(), "new");
}

#[cfg(unix)]
#[test]
fn seeded_reattached_store_root_requires_flushing_its_parent() {
    let temp = private_tempdir();
    let root = temp.path().join("store");
    let moved = temp.path().join("moved");
    let store = open(&root);
    let lease = store.lease().unwrap();
    lease.write_credential("session", Some("original")).unwrap();
    drop(lease);
    let paths = [
        root.join(OAUTH_DIR).join(LEASE_FILE),
        root.join(OAUTH_DIR).join("session"),
    ];
    let before = paths.each_ref().map(|path| fs::read(path).unwrap());
    fs::rename(&root, &moved).unwrap();
    File::open(temp.path()).unwrap().sync_all().unwrap();
    fs::rename(&moved, &root).unwrap();
    let containing = path_identity(temp.path()).unwrap();

    assert!(matches!(
        store.lease_with(lock_file, Directory::open, |directory| {
            if file_identity(directory)? == containing {
                return Err(io::Error::other("fixture root reattachment sync failure"));
            }
            directory.sync_all()
        }),
        Err(SecretError::Io(message)) if message.contains("root reattachment")
    ));
    assert_eq!(paths.each_ref().map(|path| fs::read(path).unwrap()), before);
    let lease = store.lease().unwrap();
    lease.write_credential("session", Some("new")).unwrap();
    assert_eq!(
        lease.read_credential("session").unwrap().as_deref(),
        Some("new")
    );
}

#[cfg(unix)]
#[test]
fn seeded_oauth_refuses_a_store_root_writable_by_others() {
    use std::os::unix::fs::PermissionsExt;
    let temp = private_tempdir();
    let root = temp.path().join("store");
    fs::create_dir(&root).unwrap();
    let store = open(&root);
    let oauth = root.join(OAUTH_DIR);
    for exists in [false, true] {
        if exists {
            private_dir(&oauth, false);
        }
        for mode in [0o777, 0o770] {
            fs::set_permissions(&root, fs::Permissions::from_mode(mode)).unwrap();
            assert!(
                matches!(store.lease(), Err(SecretError::Io(message)) if message.contains("group and other write"))
            );
            assert_eq!(oauth.exists(), exists);
            assert!(!oauth.join(LEASE_FILE).exists());
        }
    }
}

#[cfg(unix)]
#[test]
fn seeded_oauth_refuses_to_repair_populated_exposed_directories() {
    use std::os::unix::fs::PermissionsExt;
    let temp = private_tempdir();
    let oauth = temp.path().join(OAUTH_DIR);
    fs::create_dir(&oauth).unwrap();
    fs::write(oauth.join("auth.session"), "foreign record").unwrap();
    for mode in [0o770, 0o750] {
        fs::set_permissions(&oauth, fs::Permissions::from_mode(mode)).unwrap();
        let store = open(temp.path());
        assert!(
            matches!(store.lease(), Err(SecretError::Io(message)) if message.contains("exposed credential directory"))
        );
        assert_eq!(
            fs::read_to_string(oauth.join("auth.session")).unwrap(),
            "foreign record"
        );
        assert_eq!(oauth.metadata().unwrap().permissions().mode() & 0o777, mode);
        assert!(!oauth.join(LEASE_FILE).exists());
    }
}

#[cfg(unix)]
#[test]
fn seeded_exposed_swap_at_descriptor_open_refuses_populated_credentials() {
    use std::os::unix::fs::PermissionsExt;
    let temp = private_tempdir();
    let path = temp.path().join(OAUTH_DIR);
    let replacement = temp.path().join("replacement");
    private_dir(&path, false);
    private_dir(&replacement, false);
    let raw = "foreign record";
    fs::write(replacement.join("auth.session"), raw).unwrap();
    fs::set_permissions(&replacement, fs::Permissions::from_mode(0o770)).unwrap();
    let root = Directory::open(temp.path()).unwrap();
    let mut swapped = false;
    assert!(check_entry(&path, true).unwrap());
    let result = root.open_credentials_with(
        OAUTH_DIR.as_ref(),
        None,
        |file| lock_file(file, Instant::now() + LEASE_WAIT),
        || {
            if !swapped {
                swapped = true;
                fs::rename(&path, temp.path().join("original"))?;
                fs::rename(&replacement, &path)?;
            }
            Directory::open(&path)?.file().try_clone()
        },
    );
    assert!(swapped);
    assert!(
        matches!(result, Err(SecretError::Io(message)) if message.contains("exposed credential directory"))
    );
    assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o770);
    assert_eq!(fs::read_to_string(path.join("auth.session")).unwrap(), raw);
    assert!(!path.join(LEASE_FILE).exists());
}

#[cfg(unix)]
#[test]
fn seeded_restricting_an_exposed_directory_does_not_make_its_records_trusted() {
    use std::os::unix::fs::PermissionsExt;
    let temp = private_tempdir();
    let path = temp.path().join(OAUTH_DIR);
    private_dir(&path, false);
    let session = path.join("auth.session");
    fs::write(&session, "foreign record").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o770)).unwrap();
    let root = Directory::open(temp.path()).unwrap();
    let result = root.open_credentials(OAUTH_DIR.as_ref(), None, |file| {
        lock_file(file, Instant::now() + LEASE_WAIT)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
        Ok(())
    });
    assert!(
        matches!(result, Err(SecretError::Io(message)) if message.contains("exposed credential directory"))
    );
    assert_eq!(fs::read_to_string(&session).unwrap(), "foreign record");
    let store = open(temp.path());
    for candidate in [&store, &store, &open(temp.path())] {
        assert!(
            matches!(candidate.lease(), Err(SecretError::Io(message)) if message.contains("exposed credential directory"))
        );
        assert_eq!(fs::read_to_string(&session).unwrap(), "foreign record");
        assert!(!path.join(LEASE_FILE).exists());
    }
    fs::rename(&path, temp.path().join("exposed")).unwrap();
    private_dir(&path, false);
    assert_eq!(
        store
            .lease()
            .unwrap()
            .read_credential("auth.session")
            .unwrap(),
        None
    );
}

#[cfg(unix)]
#[test]
fn seeded_exposed_credentials_cannot_be_reparented() {
    use std::os::unix::fs::PermissionsExt;
    let source = private_tempdir();
    let destination = private_tempdir();
    for remove_marker in [false, true] {
        let path = source.path().join(OAUTH_DIR);
        let store = open(source.path());
        store
            .lease()
            .unwrap()
            .write_credential("session", Some("original"))
            .unwrap();
        let marker = fs::read(path.join(LEASE_FILE)).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o770)).unwrap();
        assert!(
            matches!(store.lease(), Err(SecretError::Io(message)) if message.contains("exposed credential directory"))
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        if remove_marker {
            fs::remove_file(path.join(LEASE_FILE)).unwrap();
        }
        let moved = destination.path().join(OAUTH_DIR);
        fs::rename(&path, &moved).unwrap();
        assert!(
            matches!(open(destination.path()).lease(), Err(SecretError::Io(message))
            if message.contains("credential directory"))
        );
        assert_eq!(
            fs::read_to_string(moved.join("session")).unwrap(),
            "original"
        );
        if remove_marker {
            assert!(!moved.join(LEASE_FILE).exists());
        } else {
            assert_eq!(fs::read(moved.join(LEASE_FILE)).unwrap(), marker);
        }
        fs::remove_dir_all(moved).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn seeded_interrupted_private_directory_creation_recovers() {
    use std::os::unix::fs::PermissionsExt;
    let root = private_tempdir();
    let oauth = root.path().join(OAUTH_DIR);
    private_dir(&oauth, false);
    fs::set_permissions(&oauth, fs::Permissions::from_mode(0o300)).unwrap();
    let store = open(root.path());
    let lease = store.lease().unwrap();
    assert_eq!(
        oauth.metadata().unwrap().permissions().mode() & 0o7777,
        0o700
    );
    lease.write_credential("session", Some("ready")).unwrap();
    assert_eq!(
        lease.read_credential("session").unwrap().as_deref(),
        Some("ready")
    );
}

#[cfg(unix)]
#[test]
fn seeded_oauth_directory_exposure_is_rechecked_under_the_lease() {
    use std::os::unix::fs::PermissionsExt;
    let temp = private_tempdir();
    let path = temp.path().join(OAUTH_DIR);
    private_dir(&path, false);
    fs::write(path.join("auth.session"), "existing record").unwrap();
    let store = open(temp.path());
    let result = store.lease_with(
        |file, deadline| {
            lock_file(file, deadline)?;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o770))?;
            Ok(())
        },
        Directory::open,
        File::sync_all,
    );
    assert!(
        matches!(result, Err(SecretError::Io(message)) if message.contains("exposed credential directory"))
    );
    assert!(!path.join(LEASE_FILE).exists());
    assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o770);
    assert_eq!(
        fs::read_to_string(path.join("auth.session")).unwrap(),
        "existing record"
    );
}

#[cfg(unix)]
#[test]
fn seeded_held_lease_refuses_observed_exposure_even_after_mode_is_restored() {
    use std::os::unix::fs::PermissionsExt;
    let temp = private_tempdir();
    let path = temp.path().join(OAUTH_DIR);
    let store = open(temp.path());
    let lease = store.lease().unwrap();
    lease.write_credential("session", Some("original")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o770)).unwrap();
    let observer = open(temp.path());
    assert!(
        matches!(observer.lease(), Err(SecretError::Io(message)) if message.contains("exposed credential directory"))
    );
    for mode in [0o770, 0o700] {
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        for result in [
            lease.read_credential("session").map(drop),
            lease.write_credential("session", Some("replacement")),
            lease.write_credential("session", None),
        ] {
            assert!(
                matches!(result, Err(SecretError::Io(message)) if message.contains("exposed credential directory"))
            );
        }
        assert_eq!(
            fs::read_to_string(path.join("session")).unwrap(),
            "original"
        );
        assert!(!path.join(STAGING_FILE).exists());
    }
}

#[cfg(unix)]
#[test]
fn seeded_install_rechecks_exposure_after_the_permit_callback() {
    use std::os::unix::fs::PermissionsExt;
    let temp = private_tempdir();
    let path = temp.path().join(OAUTH_DIR);
    let store = open(temp.path());
    let lease = store.lease().unwrap();
    lease.write_credential("session", Some("original")).unwrap();
    let mut decided = false;
    let result = lease.write_credential_if("session", Some("replacement"), &mut || {
        decided = true;
        assert_eq!(
            fs::read_to_string(path.join(STAGING_FILE)).unwrap(),
            "replacement"
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o770)).unwrap();
        true
    });
    assert!(decided);
    assert!(
        matches!(result, Err(SecretError::Io(message)) if message.contains("exposed credential directory"))
    );
    assert!(!path.join(STAGING_FILE).exists());
    assert_eq!(
        fs::read_to_string(path.join("session")).unwrap(),
        "original"
    );
}

#[cfg(unix)]
#[test]
fn seeded_install_rechecks_the_staged_leaf_after_the_permit_callback() {
    use std::os::unix::fs::PermissionsExt;
    let root = private_tempdir();
    let directory = root.path().join(OAUTH_DIR);
    let store = open(root.path());
    let lease = store.lease().unwrap();
    lease.write_credential("session", Some("original")).unwrap();

    for replace in [false, true] {
        let result = lease.write_credential_if("session", Some("staged"), &mut || {
            let path = directory.join(STAGING_FILE);
            if replace {
                fs::remove_file(&path).unwrap();
                fs::write(&path, "different file").unwrap();
            }
            fs::set_permissions(
                &path,
                fs::Permissions::from_mode(if replace { 0o600 } else { 0o640 }),
            )
            .unwrap();
            true
        });
        assert!(matches!(result, Err(SecretError::Io(message))
            if message.contains(if replace { "staged credential" } else { "0600" })));
        assert_eq!(
            lease.read_credential("session").unwrap().as_deref(),
            Some("original")
        );
        assert!(!directory.join(STAGING_FILE).exists());
    }
}

#[cfg(unix)]
#[test]
fn seeded_reattachment_during_install_requires_a_post_install_flush() {
    let root = private_tempdir();
    let oauth = root.path().join(OAUTH_DIR);
    let moved = root.path().join("moved");
    let store = open(root.path());
    let lease = store
        .lease_with(lock_file, Directory::open, File::sync_all)
        .unwrap();
    lease.write_credential("session", Some("original")).unwrap();
    let parent = Directory::open(root.path()).unwrap();
    let identity = file_identity(parent.file()).unwrap();

    for fail in [true, false] {
        let value = if fail { "installed" } else { "confirmed" };
        let decided = Cell::new(false);
        let mut confirmed = false;
        let result = lease.write_with_discard(
            "session",
            Some(value),
            &mut || {
                fs::rename(&oauth, &moved).unwrap();
                parent.file().sync_all().unwrap();
                fs::rename(&moved, &oauth).unwrap();
                decided.set(true);
                true
            },
            |name| lease.directory.remove(name),
            |file| {
                if decided.get() && file_identity(file)? == identity {
                    assert_eq!(fs::read_to_string(oauth.join("session"))?, value);
                    confirmed = true;
                    if fail {
                        return Err(io::Error::other("fixture post-install flush failure"));
                    }
                }
                file.sync_all()
            },
        );
        if fail {
            assert!(
                matches!(result, Err(SecretError::DurabilityUnknown(message))
                if message.contains("post-install flush failure"))
            );
            lease.confirm_durability().unwrap();
        } else {
            assert_eq!(result, Ok(true));
        }
        assert!(confirmed);
        assert!(decided.get());
        assert_eq!(
            lease.read_credential("session").unwrap().as_deref(),
            Some(value)
        );
    }
}

#[cfg(unix)]
#[test]
fn seeded_parent_lock_timeout_still_records_exposure() {
    use std::os::unix::fs::PermissionsExt;
    let temp = private_tempdir();
    let path = temp.path().join(OAUTH_DIR);
    let store = open(temp.path());
    store
        .lease()
        .unwrap()
        .write_credential("session", Some("original"))
        .unwrap();
    let parent = Directory::open(temp.path()).unwrap();
    lock_file(parent.file(), Instant::now() + LEASE_WAIT).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o770)).unwrap();
    let observer = open(temp.path());
    assert!(matches!(observer.lease(), Err(SecretError::Busy)));
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    drop(parent);
    assert!(
        matches!(observer.lease(), Err(SecretError::Io(message)) if message.contains("exposed credential directory"))
    );
    assert_eq!(
        fs::read_to_string(path.join("session")).unwrap(),
        "original"
    );
}

#[cfg(unix)]
#[test]
fn seeded_held_lease_flushes_the_reattached_parent_before_install() {
    let temp = private_tempdir();
    let root = temp.path();
    let oauth = root.join(OAUTH_DIR);
    let moved = root.join("removed");
    let store = open(root);
    let lease = store
        .lease_with(lock_file, Directory::open, File::sync_all)
        .unwrap();
    lease.write_credential("session", Some("original")).unwrap();
    let parent = Directory::open(root).unwrap();
    fs::rename(&oauth, &moved).unwrap();
    parent.file().sync_all().unwrap();
    fs::rename(&moved, &oauth).unwrap();

    let identity = file_identity(parent.file()).unwrap();
    let mut attempted = false;
    let result = lease.write_with_discard(
        "session",
        Some("replacement"),
        &mut || true,
        |name| lease.directory.remove(name),
        |directory| {
            if file_identity(directory)? == identity {
                attempted = true;
                assert_eq!(fs::read_to_string(oauth.join(STAGING_FILE))?, "replacement");
                return Err(io::Error::other(
                    "fixture held-lease attachment sync failure",
                ));
            }
            directory.sync_all()
        },
    );
    assert!(
        matches!(result, Err(SecretError::Io(message)) if message.contains("held-lease attachment sync failure"))
    );
    assert!(attempted);
    assert!(!oauth.join(STAGING_FILE).exists());
    assert_eq!(
        lease.read_credential("session").unwrap().as_deref(),
        Some("original")
    );
    lease
        .write_credential("session", Some("replacement"))
        .unwrap();
    assert_eq!(
        lease.read_credential("session").unwrap().as_deref(),
        Some("replacement")
    );
}

#[cfg(unix)]
#[test]
fn seeded_cold_replacement_recovers_after_deleting_an_exposed_directory() {
    use std::os::unix::fs::PermissionsExt;
    for replacement in [None, Some(0o700), Some(0o077)] {
        let temp = private_tempdir();
        let path = temp.path().join(OAUTH_DIR);
        let store = open(temp.path());
        store
            .lease()
            .unwrap()
            .write_credential("session", Some("old"))
            .unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o770)).unwrap();
        assert!(
            matches!(store.lease(), Err(SecretError::Io(message)) if message.contains("exposed credential directory"))
        );
        drop(store);
        fs::remove_dir_all(&path).unwrap();
        if let Some(mode) = replacement {
            private_dir(&path, false);
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        }
        let cold = open(temp.path());
        let lease = cold.lease().unwrap();
        assert_eq!(
            path.metadata().unwrap().permissions().mode() & 0o7777,
            0o700
        );
        assert_eq!(lease.read_credential("session").unwrap(), None);
        lease.write_credential("session", Some("new")).unwrap();
        assert_eq!(
            lease.read_credential("session").unwrap().as_deref(),
            Some("new")
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn seeded_removed_directory_acl_still_refuses_populated_credentials() {
    use std::process::Command;
    let root = private_tempdir();
    let path = root.path().join(OAUTH_DIR);
    let store = open(root.path());
    let held = store.lease().unwrap();
    held.write_credential("session", Some("original")).unwrap();
    assert!(Command::new("/bin/chmod")
        .args(["+a", "everyone allow list"])
        .arg(&path)
        .status()
        .unwrap()
        .success());
    let observer = open(root.path());
    assert!(
        matches!(observer.lease(), Err(SecretError::Io(message)) if message.contains("extended ACL"))
    );
    assert!(Command::new("/bin/chmod")
        .arg("-N")
        .arg(&path)
        .status()
        .unwrap()
        .success());
    assert!(
        matches!(held.read_credential("session"), Err(SecretError::Io(message)) if message.contains("exposed credential directory"))
    );
    drop(held);
    assert!(
        matches!(observer.lease(), Err(SecretError::Io(message)) if message.contains("exposed credential directory"))
    );
    assert_eq!(
        fs::read_to_string(path.join("session")).unwrap(),
        "original"
    );
}

#[cfg(unix)]
#[test]
fn seeded_group_writable_oauth_directory_is_private_before_use() {
    use std::os::unix::fs::PermissionsExt;
    let temp = private_tempdir();
    let oauth = temp.path().join(OAUTH_DIR);
    fs::create_dir(&oauth).unwrap();
    fs::set_permissions(&oauth, fs::Permissions::from_mode(0o770)).unwrap();
    let store = open(temp.path());
    let lease = store.lease().unwrap();
    assert_eq!(
        oauth.metadata().unwrap().permissions().mode() & 0o7777,
        0o700
    );
    lease.write_credential("session", Some("private")).unwrap();
    assert_eq!(
        lease.read_credential("session").unwrap().as_deref(),
        Some("private")
    );
}

#[cfg(unix)]
#[test]
fn seeded_credential_reads_require_private_single_link_leaves() {
    use std::os::unix::fs::PermissionsExt;
    let temp = private_tempdir();
    let store = open(temp.path());
    let lease = store.lease().unwrap();
    let leaf = temp.path().join(OAUTH_DIR).join("session");
    let other = temp.path().join("outside");
    lease.write_credential("session", Some("login")).unwrap();
    fs::hard_link(&leaf, &other).unwrap();
    assert!(
        matches!(lease.read_credential("session"), Err(SecretError::Io(message))
        if message.contains("single link"))
    );
    fs::remove_file(other).unwrap();
    for mode in [0o700, 0o640, 0o4600] {
        fs::set_permissions(&leaf, fs::Permissions::from_mode(mode)).unwrap();
        assert!(
            matches!(lease.read_credential("session"), Err(SecretError::Io(message)) if message.contains("0600")),
            "credential mode {mode:o} must be refused"
        );
    }
    fs::set_permissions(leaf, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(
        lease.read_credential("session").unwrap().as_deref(),
        Some("login")
    );
}

#[cfg(any(target_vendor = "apple", target_os = "android"))]
#[test]
fn seeded_production_constructor_requires_protected_storage() {
    let temp = private_tempdir();
    let root = temp.path().join("store");
    let backend = LoggedFileBackend::new(&root, Default::default());
    assert!(matches!(
        backend.oauth_store(),
        Err(SecretError::Unavailable(_))
    ));
    assert!(!root.exists());
}

#[cfg(unix)]
#[test]
fn seeded_readiness_marker_requires_a_single_link() {
    let temp = private_tempdir();
    let oauth = temp.path().join(OAUTH_DIR);
    let marker = oauth.join(LEASE_FILE);
    let other = temp.path().join("other");
    let store = open(temp.path());
    drop(store.lease().unwrap());
    fs::write(&other, "unchanged").unwrap();
    fs::remove_file(&marker).unwrap();
    fs::hard_link(&other, &marker).unwrap();
    let refused = store.lease();
    assert_eq!(fs::read_to_string(other).unwrap(), "unchanged");
    assert!(matches!(refused, Err(SecretError::Io(message)) if message.contains("single link")));
    assert!(!oauth.join("session").exists());
    fs::remove_file(marker).unwrap();
    assert!(store.lease().is_ok());
}

#[cfg(unix)]
fn moved_readiness(rename_root: bool) {
    use std::os::unix::fs::MetadataExt;
    let temp = private_tempdir();
    let source = temp.path().join("source");
    let store = open(&source);
    drop(store.lease().unwrap());
    let destination = if rename_root {
        let destination = temp.path().join("destination");
        fs::rename(source, &destination).unwrap();
        destination
    } else {
        let previous = temp.path().join("previous");
        fs::rename(&source, &previous).unwrap();
        private_dir(&source, false);
        fs::rename(previous.join(OAUTH_DIR), source.join(OAUTH_DIR)).unwrap();
        source
    };
    let ready = destination.join(OAUTH_DIR).join(LEASE_FILE);
    let previous = fs::read(&ready).unwrap();
    let parent = destination.metadata().unwrap();
    let matches_parent = |directory: &File| {
        let meta = directory.metadata().unwrap();
        (meta.dev(), meta.ino()) == (parent.dev(), parent.ino())
    };
    let reopened = open(&destination);
    assert!(matches!(
        reopened.lease_with(lock_file, Directory::open, |dir| {
            if matches_parent(dir) {
                return Err(io::Error::other("test destination parent flush failure"));
            }
            dir.sync_all()
        }),
        Err(SecretError::Io(_))
    ));
    assert_eq!(fs::read(&ready).unwrap(), previous);
    assert!(!destination.join(OAUTH_DIR).join("session").exists());
    let mut flushed = false;
    let lease = reopened
        .lease_with(lock_file, Directory::open, |dir| {
            dir.sync_all()?;
            flushed |= matches_parent(dir);
            Ok(())
        })
        .unwrap();
    assert!(flushed);
    lease.write_credential("session", Some("login")).unwrap();
    assert_ne!(fs::read(&ready).unwrap(), previous);
    assert_eq!(
        lease.read_credential("session").unwrap().as_deref(),
        Some("login")
    );
}

#[cfg(unix)]
#[test]
fn seeded_unopenable_store_root_parent_refuses_oauth_initialization() {
    use std::os::unix::fs::PermissionsExt;
    let temp = private_tempdir();
    let search = temp.path().join("search");
    let root = search.join("store");
    private_dir(&root, true);
    let store = open(&root);
    fs::set_permissions(&search, fs::Permissions::from_mode(0o111)).unwrap();
    let can_read = Directory::open(&search).is_ok();
    let result = store.lease();
    fs::set_permissions(&search, fs::Permissions::from_mode(0o700)).unwrap();
    if !can_read {
        assert!(matches!(result, Err(SecretError::Io(_))));
        assert!(!root.join(OAUTH_DIR).exists());
    }
    let lease = store.lease().unwrap();
    lease.write_credential("session", Some("login")).unwrap();
    assert_eq!(
        lease.read_credential("session").unwrap().as_deref(),
        Some("login")
    );
}

#[cfg(unix)]
#[test]
fn seeded_new_oauth_link_requires_an_openable_parent() {
    let root = private_tempdir();
    let store = open(root.path());
    let oauth = root.path().join(OAUTH_DIR);
    for exists in [false, true] {
        if exists {
            fs::create_dir(&oauth).unwrap();
        }
        for _ in 0..2 {
            let result = store.lease_with(
                lock_file,
                |path| {
                    assert_eq!(path, root.path());
                    Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "fixture parent open refusal",
                    ))
                },
                File::sync_all,
            );
            assert!(
                matches!(result, Err(SecretError::Io(message)) if message.contains("fixture parent open refusal"))
            );
            assert_eq!(oauth.exists(), exists);
            if exists {
                assert!(fs::read_dir(&oauth).unwrap().next().is_none());
            }
        }
    }
    let lease = store.lease().unwrap();
    lease.write_credential("session", Some("login")).unwrap();
    assert_eq!(
        lease.read_credential("session").unwrap().as_deref(),
        Some("login")
    );
}

#[cfg(windows)]
#[test]
fn seeded_windows_file_credentials_require_acl_isolation() {
    let temp = private_tempdir();
    let root = temp.path().join("store");
    let oauth = root.join(OAUTH_DIR);
    let backend = LoggedFileBackend::new(&root, Default::default());
    assert!(
        matches!(backend.oauth_store(), Err(SecretError::Unavailable(message)) if message.contains("Credential Manager"))
    );
    assert!(!root.exists());
    fs::create_dir_all(&oauth).unwrap();
    let session = oauth.join("auth.session");
    fs::write(&session, "existing record").unwrap();
    assert!(
        matches!(backend.oauth_store(), Err(SecretError::Unavailable(message)) if message.contains("Credential Manager"))
    );
    assert_eq!(fs::read_to_string(session).unwrap(), "existing record");
    assert!(!oauth.join(LEASE_FILE).exists());
}

#[cfg(target_os = "macos")]
#[test]
fn seeded_oauth_refuses_directory_acls_before_and_after_locking() {
    use std::process::Command;
    for (root_acl, during_lock) in [(true, false), (false, false), (true, true), (false, true)] {
        let temp = private_tempdir();
        let oauth = temp.path().join(OAUTH_DIR);
        private_dir(&oauth, false);
        let target = if root_acl { temp.path() } else { &oauth };
        let add_acl = || {
            assert!(Command::new("/bin/chmod")
                .args(["+a", "everyone allow add_file,delete_child"])
                .arg(target)
                .status()
                .unwrap()
                .success());
        };
        let store = open(temp.path());
        if !during_lock {
            add_acl();
        }
        let mut locked = false;
        let result = store.lease_with(
            |file, deadline| {
                lock_file(file, deadline)?;
                locked = true;
                add_acl();
                Ok(())
            },
            Directory::open,
            File::sync_all,
        );
        assert_eq!(locked, during_lock);
        assert!(
            matches!(result, Err(SecretError::Io(message)) if message.contains("extended ACL"))
        );
        assert!(!oauth.join(LEASE_FILE).exists());
        assert!(Command::new("/bin/chmod")
            .arg("-N")
            .arg(target)
            .status()
            .unwrap()
            .success());
        assert!(store.lease().is_ok());
    }
}

#[cfg(unix)]
#[test]
fn seeded_existing_unconfirmed_directory_links_require_sync_under_the_lease() {
    use std::os::unix::fs::MetadataExt;
    for depth in [1, 8] {
        let start = Instant::now();
        let temp = private_tempdir();
        let root = (0..depth).fold(temp.path().canonicalize().unwrap(), |path, n| {
            path.join(n.to_string())
        });
        let oauth = root.join(OAUTH_DIR);
        private_dir(&oauth, true);
        let path = oauth.join(LEASE_FILE);
        Directory::open(&oauth)
            .unwrap()
            .open_marker(LEASE_FILE)
            .unwrap();

        let identity = |meta: fs::Metadata| (meta.dev(), meta.ino());
        let ancestors =
            [root.as_path(), root.parent().unwrap()].map(|dir| identity(dir.metadata().unwrap()));
        let first = open(&root);
        assert!(matches!(
            first.lease_with(lock_file, Directory::open, |dir| {
                let competing_lock = Directory::open(&oauth)?;
                assert!(matches!(
                    competing_lock.file().try_lock(),
                    Err(fs::TryLockError::WouldBlock)
                ));
                if identity(dir.metadata()?) == ancestors[1] {
                    return Err(io::Error::other("fixture parent sync failure"));
                }
                dir.sync_all()
            }),
            Err(SecretError::Io(_))
        ));
        assert_eq!(path.metadata().unwrap().len(), 0);

        let second = open(&root);
        let mut synced = Vec::new();
        let mut marker_flushes = 0;
        let lease = second
            .lease_with(lock_file, Directory::open, |dir| {
                dir.sync_all()?;
                let metadata = dir.metadata()?;
                if metadata.is_dir() {
                    synced.push(identity(metadata));
                } else {
                    marker_flushes += 1;
                }
                Ok(())
            })
            .unwrap();
        let canonical = root.canonicalize().unwrap();
        let mut expected: Vec<_> = canonical
            .ancestors()
            .map(|dir| identity(dir.metadata().unwrap()))
            .collect();
        expected.push(identity(oauth.metadata().unwrap()));
        assert_eq!(synced, expected);
        assert_eq!(marker_flushes, 1);
        let commit_started = Instant::now();
        let mut commit = Vec::new();
        assert_eq!(
            lease.write_with_discard(
                "session",
                Some("login"),
                &mut || true,
                |name| lease.directory.remove(name),
                |dir| {
                    dir.sync_all()?;
                    commit.push(identity(dir.metadata()?));
                    Ok(())
                }
            ),
            Ok(true)
        );
        let ancestry = &expected[..expected.len() - 1];
        assert_eq!(commit.len(), 2 * ancestry.len());
        assert_eq!(&commit[..ancestry.len()], ancestry);
        assert_eq!(&commit[ancestry.len()..], ancestry);
        println!(
            "nesting {depth}, {} ancestor syncs at commit, {:?}",
            commit.len(),
            commit_started.elapsed()
        );
        drop(lease);

        let mut warm = Vec::new();
        let reopened = first
            .lease_with(lock_file, Directory::open, |dir| {
                dir.sync_all()?;
                warm.push(identity(dir.metadata()?));
                Ok(())
            })
            .unwrap();
        assert_eq!(warm, expected);
        assert_eq!(
            reopened.read_credential("session").unwrap().as_deref(),
            Some("login")
        );
        println!(
            "new nesting {depth}, {} directory syncs on recovery, {} when ready, {:?}",
            synced.len(),
            warm.len(),
            start.elapsed()
        );
    }
}

#[cfg(unix)]
#[test]
fn seeded_recovered_stage_unlink_must_be_synced_even_on_an_absent_retry() {
    let root = private_tempdir();
    let backend = open(root.path());
    drop(backend.lease().unwrap());
    let oauth = root.path().join(OAUTH_DIR);
    let stage = oauth.join(STAGING_FILE);
    let directory = Directory::open(&oauth).unwrap();
    let mut file = directory.open_stage(STAGING_FILE).unwrap();
    file.write_all(b"staged-refresh").unwrap();
    file.sync_all().unwrap();
    drop(file);
    directory.file().sync_all().unwrap();
    drop(directory);

    let refusal = || {
        let mut attempted = 0;
        assert!(matches!(
            backend.lease_with(lock_file, Directory::open, |directory| {
                if file_identity(directory)? != path_identity(&oauth)? {
                    return directory.sync_all();
                }
                assert!(!stage.exists(), "sync must follow the unlink");
                attempted += 1;
                Err(io::Error::other("fixture stage unlink sync failure"))
            }),
            Err(SecretError::DurabilityUnknown(_))
        ));
        assert_eq!(attempted, 1);
    };
    refusal();
    assert!(!stage.exists());
    refusal();
    let lease = backend.lease().unwrap();
    fs::write(&stage, "fixture").unwrap();
    assert!(matches!(
        lease.write_credential("refresh", Some("replacement")),
        Err(SecretError::Io(_))
    ));
    assert_eq!(fs::read_to_string(&stage).unwrap(), "fixture");
    assert!(!oauth.join("refresh").exists());
    drop(lease);

    let reopened = backend.lease().unwrap();
    assert!(!stage.exists());
    reopened
        .write_credential("refresh", Some("replacement"))
        .unwrap();
    assert_eq!(
        reopened.read_credential("refresh").unwrap().as_deref(),
        Some("replacement")
    );
}
#[cfg(unix)]
#[test]
fn seeded_writes_require_unflushed_links_above_the_store_parent() {
    use crate::file::read_file;
    let temp = private_tempdir();
    let base = temp.path();
    let app = base.join("app");
    let root = app.join("state/store");
    let ordinary = LoggedFileBackend::new(&root, Default::default());
    let oauth = open(&root);
    ordinary.write_typed("token", Some("before")).unwrap();
    oauth
        .lease()
        .unwrap()
        .write_credential("session", Some("before"))
        .unwrap();

    let moved = base.join("moved");
    fs::rename(&app, &moved).unwrap();
    File::open(base).unwrap().sync_all().unwrap();
    fs::rename(&moved, &app).unwrap();
    let base_id = path_identity(base).unwrap();
    for fail in [true, false] {
        let mut syncs = 0;
        let mut sync = |dir: &File| {
            if file_identity(dir)? == base_id {
                syncs += 1;
                let expected = if !fail && syncs == 2 {
                    "after"
                } else {
                    "before"
                };
                assert_eq!(read_file(&root.join("token"))?.as_deref(), Some(expected));
                assert_eq!(
                    read_file(&root.join(OAUTH_DIR).join("session"))?.as_deref(),
                    Some("before")
                );
                if fail {
                    return Err(io::Error::other("fixture unflushed app link"));
                }
            }
            dir.sync_all()
        };
        let result = ordinary.write_typed_with("token", Some("after"), Directory::open, &mut sync);
        assert_eq!(result.is_err(), fail);
        if !fail {
            // Restore the baseline before exercising the OAuth write.
            assert_eq!(
                ordinary.read_typed("token").unwrap().as_deref(),
                Some("after")
            );
            ordinary.write_typed("token", Some("before")).unwrap();
        }
        let result = oauth.lease_with(lock_file, Directory::open, &mut sync);
        if fail {
            assert!(
                matches!(result, Err(SecretError::Io(message)) if message.contains("unflushed app link"))
            );
        } else {
            result
                .unwrap()
                .write_credential("session", Some("after"))
                .unwrap();
        }
        assert_eq!(syncs, if fail { 2 } else { 3 });
    }
    assert_eq!(
        oauth
            .lease()
            .unwrap()
            .read_credential("session")
            .unwrap()
            .as_deref(),
        Some("after")
    );
}

#[cfg(unix)]
#[test]
fn seeded_stage_unlink_eio_preserves_refusal_and_retries_under_the_lease() {
    let root = private_tempdir();
    let store = open(root.path());
    let oauth = root.path().join(OAUTH_DIR);
    let stage = oauth.join(STAGING_FILE);
    for reopen in [false, true] {
        let lease = store
            .lease_with(lock_file, Directory::open, File::sync_all)
            .unwrap();
        assert_eq!(
            lease.write_with_discard(
                "session",
                Some("expired"),
                &mut || false,
                |name| {
                    assert_eq!(name, STAGING_FILE);
                    assert_eq!(fs::read_to_string(&stage)?, "expired");
                    Err(io::Error::from_raw_os_error(libc::EIO))
                },
                File::sync_all
            ),
            Ok(false)
        );
        assert_eq!(lease.read_credential("session").unwrap(), None);
        assert!(stage.exists());
        if reopen {
            drop(lease);
            let fresh = store.lease().unwrap();
            assert!(!stage.exists());
            assert_eq!(fresh.read_credential("session").unwrap(), None);
        } else {
            lease.write_credential("session", Some("retry")).unwrap();
            assert!(!stage.exists());
            assert_eq!(
                lease.read_credential("session").unwrap().as_deref(),
                Some("retry")
            );
            lease.write_credential("session", None).unwrap();
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn seeded_credential_read_refuses_leaf_acl() {
    use std::process::Command;
    let temp = private_tempdir();
    let store = open(temp.path());
    let lease = store.lease().unwrap();
    lease.write_credential("session", Some("login")).unwrap();
    let path = temp.path().join(OAUTH_DIR).join("session");
    assert!(Command::new("/bin/chmod")
        .args(["+a", "everyone allow read"])
        .arg(&path)
        .status()
        .unwrap()
        .success());
    assert!(
        matches!(lease.read_credential("session"), Err(SecretError::Io(message))
        if message.contains("extended ACL"))
    );
}

#[cfg(unix)]
#[test]
fn seeded_observed_exposure_follows_credentials_back_to_the_recorded_parent() {
    use std::os::unix::fs::PermissionsExt;
    for mode in [0o750, 0o077] {
        let source = private_tempdir();
        let destination = private_tempdir();
        let from = source.path().join(OAUTH_DIR);
        let to = destination.path().join(OAUTH_DIR);
        let original = open(source.path());
        original
            .lease()
            .unwrap()
            .write_credential("session", Some("original"))
            .unwrap();
        fs::rename(&from, &to).unwrap();
        fs::set_permissions(&to, fs::Permissions::from_mode(mode)).unwrap();
        assert!(
            matches!(open(destination.path()).lease(), Err(SecretError::Io(message)) if message.contains("exposed credential directory"))
        );
        fs::set_permissions(&to, fs::Permissions::from_mode(0o700)).unwrap();
        fs::rename(&to, &from).unwrap();
        for reopened in [&original, &open(source.path())] {
            assert!(
                matches!(reopened.lease(), Err(SecretError::Io(message)) if message.contains("exposed credential directory"))
            );
        }
        assert_eq!(
            fs::read_to_string(from.join("session")).unwrap(),
            "original"
        );
    }
}

#[cfg(unix)]
#[test]
fn seeded_readiness_replacement_keeps_the_previous_inode_intact() {
    let root = private_tempdir();
    let before = root.path().join("before");
    let after = root.path().join("after");
    let store = open(&before);
    store
        .lease()
        .unwrap()
        .write_credential("session", Some("original"))
        .unwrap();
    let marker = before.join(OAUTH_DIR).join(LEASE_FILE);
    let mut previous = File::open(&marker).unwrap();
    let binding = fs::read(&marker).unwrap();
    fs::rename(&before, &after).unwrap();
    let marker = after.join(OAUTH_DIR).join(LEASE_FILE);
    let reopened = open(&after);
    let refused = reopened.lease_with(lock_file, Directory::open, |file| {
        if file.metadata()?.is_file() {
            assert_eq!(fs::read(&marker)?, binding);
            return Err(io::Error::other("test readiness stage flush refusal"));
        }
        file.sync_all()
    });
    assert!(
        matches!(refused, Err(SecretError::Io(message)) if message.contains("test readiness stage flush refusal"))
    );
    assert_eq!(fs::read(&marker).unwrap(), binding);
    let lease = reopened.lease().unwrap();
    assert_eq!(
        lease.read_credential("session").unwrap().as_deref(),
        Some("original")
    );
    let mut observed = Vec::new();
    previous.read_to_end(&mut observed).unwrap();
    assert_eq!(observed, binding);
    assert_ne!(fs::read(marker).unwrap(), binding);
}

#[cfg(unix)]
#[test]
fn seeded_held_lease_checks_readiness_before_and_after_installation() {
    let temp = private_tempdir();
    let path = temp.path().join(OAUTH_DIR);
    let marker = path.join(LEASE_FILE);
    let store = open(temp.path());
    let lease = store
        .lease_with(lock_file, Directory::open, File::sync_all)
        .unwrap();
    fs::remove_file(&marker).unwrap();
    assert!(matches!(
        lease.write_credential("session", Some("first")),
        Err(SecretError::Io(_))
    ));
    assert!(!path.join("session").exists());
    drop(lease);

    let lease = store
        .lease_with(lock_file, Directory::open, File::sync_all)
        .unwrap();
    let before = fs::read(&marker).unwrap();
    assert!(matches!(
        lease.write_with_discard(
            "session",
            Some("first"),
            &mut || true,
            |stage| lease.directory.remove(stage),
            |directory| {
                if path.join("session").exists() && marker.exists() {
                    // A replacement with the same binding still breaks the held marker identity.
                    fs::rename(&marker, path.join("old-marker"))?;
                    lease
                        .directory
                        .open_marker(LEASE_FILE)?
                        .write_all(&before)?;
                }
                directory.sync_all()
            },
        ),
        Err(SecretError::DurabilityUnknown(_))
    ));
    assert_eq!(fs::read_to_string(path.join("session")).unwrap(), "first");
}

#[cfg(target_os = "linux")]
#[test]
fn seeded_linux_posix_acls_are_refused_on_the_parent_directory_and_leaf() {
    use std::ffi::CStr;
    use std::os::fd::AsRawFd;

    fn set_acl(file: &File, name: &CStr) {
        let owner_mode: u16 = if file.metadata().unwrap().is_dir() {
            7
        } else {
            6
        };
        let mut acl = 2u32.to_le_bytes().to_vec();
        for (tag, mode, id) in [
            (1u16, owner_mode, u32::MAX),
            (2, 4, 65534),
            (4, 0, u32::MAX),
            (16, 0, u32::MAX),
            (32, 0, u32::MAX),
        ] {
            acl.extend(tag.to_le_bytes());
            acl.extend(mode.to_le_bytes());
            acl.extend(id.to_le_bytes());
        }
        // The ACL bytes encode the kernel's POSIX ACL xattr format.
        assert_eq!(
            unsafe {
                libc::fsetxattr(
                    file.as_raw_fd(),
                    name.as_ptr(),
                    acl.as_ptr().cast(),
                    acl.len(),
                    0,
                )
            },
            0,
            "{}",
            io::Error::last_os_error()
        );
    }

    for entry in ["parent", "directory", "leaf"] {
        let root = private_tempdir();
        let path = root.path().join(OAUTH_DIR);
        let leaf = path.join("session");
        let store = open(root.path());
        let lease = store.lease().unwrap();
        lease.write_credential("session", Some("original")).unwrap();
        let target = match entry {
            "parent" => root.path(),
            "directory" => &path,
            _ => &leaf,
        };
        let affected = File::open(target).unwrap();
        let access = c"system.posix_acl_access";
        let default = c"system.posix_acl_default";
        set_acl(&affected, access);
        if entry == "directory" {
            set_acl(&affected, default);
        }
        assert!(
            matches!(lease.read_credential("session"), Err(SecretError::Io(message)) if message.contains("extended ACL")),
            "{entry}"
        );
        // Remove the observed ACL without changing the directory's identity.
        assert_eq!(
            unsafe { libc::fremovexattr(affected.as_raw_fd(), access.as_ptr()) },
            0
        );
        if entry == "directory" {
            assert_eq!(
                unsafe { libc::fremovexattr(affected.as_raw_fd(), default.as_ptr()) },
                0
            );
        }
        drop(lease);
        assert!(
            matches!(open(root.path()).lease(), Err(SecretError::Io(message)) if message.contains("exposed credential directory")),
            "{entry}"
        );
        assert_eq!(fs::read_to_string(&leaf).unwrap(), "original");
    }
}
