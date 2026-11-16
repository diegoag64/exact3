use exact_session_host_conformance::conform_with;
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
        &product,
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ioshost-development.json"),
    )
    .unwrap();
    let witness_path = product.parent().unwrap().join("witness");
    let mut witness = || {
        std::fs::read_to_string(&witness_path)
            .map(|s| s.parse::<u64>().unwrap())
            .unwrap_or(0)
    };
    let report =
        conform_with(&mut host, &app, &scratch, Some(&mut witness)).expect("conformance runs");
    eprintln!("iOS conformance: {report:#?}");
    assert_eq!(
        report,
        exact_session_host_conformance::Report {
            refused: vec![exact_session_host_conformance::Refusal {
                step: "typed round trip".into(),
                verb: "set-style".into(),
            }],
            unreached: vec![exact_session_host_conformance::Unreached {
                verb: "set-style".into(),
                steps: vec!["typed round trip".into()],
            }],
            edits: vec![exact_session_host::Applied::Kept],
            ..Default::default()
        }
    );
    std::fs::remove_dir_all(scratch).unwrap();
}
