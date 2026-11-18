use exact_session_host_conformance::conform;
use exact_session_web::Web;
use std::path::Path;

#[test]
fn the_web_host_conforms() {
    let scratch = tempfile::Builder::new()
        .prefix("exw-")
        .tempdir_in("/tmp")
        .unwrap();
    let app = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps/notes")
        .canonicalize()
        .unwrap();
    let mut host = Web::launch(&app, scratch.path(), "notes").expect("web launch");
    let resources: serde_json::Value = serde_json::from_slice(
        &std::fs::read(scratch.path().join("notes/resources.json")).unwrap(),
    )
    .unwrap();
    let start = std::time::Instant::now();
    let failures = conform(&mut host, &app, scratch.path()).expect("the check runs");
    eprintln!("web conformance: {:?}", start.elapsed());
    assert_eq!(failures, []);
    assert!(
        !scratch.path().join("notes").exists(),
        "the lease and outputs are released"
    );
    let pid = resources["browser"].as_u64().unwrap().to_string();
    assert!(!std::process::Command::new("kill")
        .args(["-0", &pid])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success());
    let port = resources["port"].as_u64().unwrap() as u16;
    assert!(std::net::TcpListener::bind(("127.0.0.1", port)).is_ok());
}

#[test]
fn journey_publication_names_its_pending_resource_projection() {
    let scratch = tempfile::tempdir().unwrap();
    let app = scratch.path().join("app");
    exact_session::copy_app(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes"),
        &app,
    )
    .unwrap();
    std::fs::write(
        app.join("app.contract"),
        include_str!("../../tests/scroll/app.contract"),
    )
    .unwrap();
    let result = Web::launch(&app, scratch.path(), "journey");
    let error = match result {
        Ok(_) => {
            panic!("The pending collection journey must be added to host conformance when admitted")
        }
        Err(e) => e,
    };
    assert!(
        error.contains("resource text needs a scalar projection"),
        "{error}"
    );
}
