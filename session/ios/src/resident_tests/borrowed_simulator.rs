use super::*;
use exact_session_host::lease::Holder;

pub(super) fn borrowed_launch_refusal_and_release_preserve_foreign_apps(id: &str) {
    let name = format!("borrowed-sim-{}", std::process::id());
    let root = exact_apple_tool::root().join("target").join(&name);
    fs::create_dir(&root).unwrap();
    let source = exact_apple_tool::root().join("apps/notes");
    let preexisting = Resident::launch(&name, &root.join("preexisting"), &source).unwrap();
    let simctl =
        |args: &[&str]| exact_apple_tool::simulator::simctl(args).map_err(|e| e.to_string());
    let container = |identifier| simctl(&["get_app_container", id, identifier, "data"]);
    assert!(container(&preexisting.identifier)
        .unwrap_err()
        .contains("No such file or directory"));
    simctl(&["install", id, preexisting.bundle.to_str().unwrap()]).unwrap();
    let protected =
        PathBuf::from(container(&preexisting.identifier).unwrap()).join("test-sentinel");
    fs::write(&protected, "existing app data").unwrap();
    assert!(std::process::Command::new("xcrun")
        .args(["simctl", "pbcopy", id])
        .stdin(fs::File::open(&protected).unwrap())
        .status()
        .unwrap()
        .success());

    let assert_preserved = || {
        let data = fs::read_to_string(&protected);
        let clipboard = simctl(&["pbpaste", id]);
        assert!(
            data.as_deref().ok() == Some("existing app data")
                && clipboard.as_deref().ok() == Some("existing app data"),
            "preexisting app data or pasteboard lost: {data:?}, {clipboard:?}"
        );
    };
    assert_preserved();

    let socket = root.join("occupied.sock");
    fs::write(&socket, "occupied").unwrap();
    let refusal = crate::Ios::launch_on(
        &name,
        &source,
        &root.join("refused"),
        true,
        exact_session::CarrierStarts::default(),
        || socket.clone(),
    )
    .err()
    .expect("the occupied endpoint should refuse");
    assert!(
        refusal.contains("already exists") && refusal.contains("occupied.sock"),
        "{refusal}"
    );
    assert_preserved();

    let holder = Holder::current(&name, &source).unwrap();
    let mut lease =
        pool::Device::lease(holder, &preexisting.identifier, false, |_| Ok(())).unwrap();
    let collision = lease.install(&preexisting).unwrap_err();
    assert!(
        collision.contains(&preexisting.identifier) && collision.contains("already installed"),
        "{collision}"
    );
    assert_preserved();

    let owned = Resident::launch(&format!("{name}-owned"), &root.join("owned"), &source).unwrap();
    lease.install(&owned).unwrap();
    let owned_container = PathBuf::from(container(&owned.identifier).unwrap());
    drop(lease);
    let absent = container(&owned.identifier).unwrap_err();
    assert!(absent.contains("No such file or directory"), "{absent}");
    assert!(!owned_container.exists());
    assert_preserved();
    simctl(&["uninstall", id, &preexisting.identifier]).unwrap();
    fs::remove_dir_all(root).unwrap();
}
