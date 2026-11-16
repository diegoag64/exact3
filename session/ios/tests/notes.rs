use exact_session_host_conformance::conform;
use exact_session_ios::Ios;
use std::path::Path;
#[test]
#[ignore = "creates and deletes its own iOS simulator"]
fn notes_host_conforms() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps/notes")
        .canonicalize()
        .unwrap();
    let scratch = std::env::temp_dir().join(format!("ex-ios-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let mut host = Ios::launch(
        &format!("notes-{}", std::process::id()),
        &app,
        &scratch.join("host"),
    )
    .expect("iOS host launches");
    let product = scratch
        .join("host")
        .join(format!("notes-{}", std::process::id()))
        .join("product.json");
    std::fs::copy(
        product,
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ioshost-development.json"),
    )
    .unwrap();
    let failures = conform(&mut host, &app, &scratch).expect("conformance runs");
    assert_eq!(failures, []);
    std::fs::remove_dir_all(scratch).unwrap();
}
