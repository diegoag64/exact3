use super::*;
use crate::file::file_identity;
use std::fs;
use std::os::unix::fs::PermissionsExt;

#[test]
fn seeded_mode_repair_is_bound_to_the_open_directory() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("store");
    let moved = temp.path().join("moved");
    let make_unreadable = || {
        fs::create_dir(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o300)).unwrap();
    };
    make_unreadable();
    let parent = Directory::open(temp.path()).unwrap();
    let anchor = open_permission_anchor(parent.file(), OsStr::new("store")).unwrap();
    let identity = file_identity(&anchor).unwrap();
    fs::rename(&path, &moved).unwrap();
    make_unreadable();

    make_private(&anchor, Some(identity), |mode| {
        restore_permissions(&anchor, mode)
    })
    .unwrap();
    assert_eq!(
        path.metadata().unwrap().permissions().mode() & 0o7777,
        0o300
    );
    assert_eq!(
        moved.metadata().unwrap().permissions().mode() & 0o7777,
        0o700
    );
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn seeded_exposure_records_distinguish_reused_inodes() {
    let temp = crate::file::tests::private_tempdir();
    let name = OsStr::new(".oauth~");
    let path = temp.path().join(name);
    let parent = Directory::open(temp.path()).unwrap();
    parent.create_child(name).unwrap();
    // Use this inode and a different birth time to reproduce reuse deterministically.
    let mut stale = Exposure::from_metadata(&path.metadata().unwrap());
    let actual = stale.created;
    stale.created = Some(actual.unwrap_or_default() + std::time::Duration::from_secs(1));
    parent.record_exposure(&stale).unwrap();
    Directory::open(&path)
        .unwrap()
        .open_credential_stage("session")
        .unwrap()
        .write_all(b"fresh")
        .unwrap();
    let result = parent.open_credentials(name, None, |_| Ok(()));
    let directory = if actual.is_some() {
        result.unwrap()
    } else {
        assert!(
            matches!(result, Err(SecretError::Io(message)) if message.contains("exposed credential directory"))
        );
        assert_eq!(fs::read_to_string(path.join("session")).unwrap(), "fresh");
        return;
    };
    assert_eq!(
        file_identity(directory.file()).unwrap().index,
        stale.identity.index
    );
    assert_eq!(
        directory.read_credential("session").unwrap().as_deref(),
        Some("fresh")
    );
    assert!(directory.check_credential_directory(&parent).is_ok());
}

#[test]
fn seeded_exposure_marker_is_synced_inside_a_sticky_directory() {
    use std::os::unix::fs::MetadataExt;
    let temp = crate::file::tests::private_tempdir();
    let path = temp.path().join("exposed");
    fs::create_dir(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o770)).unwrap();
    let anchor = File::open(&path).unwrap();
    let mode = || path.metadata().unwrap().mode() & 0o7777;
    let protect = |sync: &mut dyn FnMut(&File) -> io::Result<()>| {
        protect_exposure(
            Mode::from_raw_mode(mode() as rustix::fs::RawMode),
            |mode| restore_permissions(&anchor, mode),
            || anchor.try_clone(),
            sync,
        )
    };
    protect(&mut |_| panic!("an empty directory needs no marker")).unwrap();
    assert_eq!(mode(), 0o770);

    fs::write(path.join("session"), "exposed").unwrap();
    let mut synced = Vec::new();
    protect(&mut |file| {
        synced.push(file_identity(file)?);
        file.sync_all()
    })
    .unwrap();
    let marker = fs::symlink_metadata(path.join(EXPOSURE_FILE)).unwrap();
    assert!(marker.is_file());
    assert_eq!((marker.nlink(), marker.mode() & 0o7777), (1, 0o600));
    let directory = file_identity(&anchor).unwrap();
    assert!(synced == [unix_identity(&marker), directory]);
    assert_eq!(mode(), 0o1770);

    fs::remove_file(path.join(EXPOSURE_FILE)).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o770)).unwrap();
    let refused = protect(&mut |file| {
        if file.metadata()?.is_file() {
            return Err(io::Error::other("test marker flush refusal"));
        }
        file.sync_all()
    });
    assert!(matches!(refused, Err(error) if error.to_string() == "test marker flush refusal"));
    assert_eq!(mode(), 0o1770);
}

#[test]
fn seeded_interrupted_exposure_recording_keeps_the_directory_exposed() {
    use std::os::unix::fs::MetadataExt;
    let name = OsStr::new(".oauth~");
    // Recording stopped after setting its sticky working mode, before either marker existed.
    let interrupted = |mode: u32| {
        let temp = crate::file::tests::private_tempdir();
        let parent = Directory::open(temp.path()).unwrap();
        parent.create_child(name).unwrap();
        let path = temp.path().join(name);
        let held = Directory::open(&path).unwrap();
        let mut planted = held.open_credential_stage("session").unwrap();
        planted.write_all(b"planted").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        (temp, parent, path, held)
    };
    let recorded = |parent: &Directory, path: &Path, mode: u32| {
        let metadata = path.metadata().unwrap();
        assert_eq!(metadata.mode() & 0o7777, mode);
        assert!(fs::symlink_metadata(path.join(EXPOSURE_FILE))
            .unwrap()
            .is_file());
        let exposure = Exposure::from_metadata(&metadata);
        assert!(parent.has_exposure(&exposure).unwrap());
        assert_eq!(fs::read_to_string(path.join("session")).unwrap(), "planted");
    };
    let exposed = |error: &dyn std::fmt::Display| {
        error
            .to_string()
            .contains("remove the exposed credential directory")
    };
    // Unreadable, the directory is inspected through its permission anchor.
    for mode in [0o1700, 0o1300] {
        let (_temp, parent, path, _) = interrupted(mode);
        let inspected = parent.inspect_credentials(name, None, || {
            Ok(rustix::fs::openat(parent.file(), name, DIR, Mode::empty())?.into())
        });
        assert!(
            matches!(inspected, Ok(CredentialDirectory::Exposed(..))),
            "{mode:o}"
        );
        recorded(&parent, &path, mode);
        let opened = parent.open_credentials(name, None, |_| Ok(()));
        assert!(
            matches!(opened, Err(SecretError::Io(message)) if exposed(&message)),
            "{mode:o}"
        );
        recorded(&parent, &path, mode);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();

        let (_temp, parent, path, held) = interrupted(mode);
        let checked = held.check_credential_directory(&parent);
        assert!(matches!(checked, Err(error) if exposed(&error)), "{mode:o}");
        recorded(&parent, &path, mode);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    }
}
