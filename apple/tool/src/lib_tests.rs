use super::*;
#[test]
fn failed_qualification_keeps_its_artifacts() {
    let evidence =
        serde_json::json!({"cases": [{"name": "url", "pass": false, "error": "no delivery"}]});
    let outcome = qualification_outcome(
        evidence.clone(),
        vec![Artifact {
            path: "tree.json".into(),
            revision: "sha256:test".into(),
            bytes: 19,
        }],
    );
    assert_eq!(outcome.result, evidence);
    assert_eq!(outcome.artifacts[0].bytes, 19);
    assert_eq!(outcome.findings.len(), 1);
    assert_eq!(outcome.findings[0].class, exact_diag::Class::Finding);
}

#[test]
fn a_tool_that_will_not_start_is_the_environment() {
    let failure = run("exact-no-such-tool", &[]).unwrap_err();
    assert_eq!(failure.class(), exact_diag::Class::Environment);
    let refused = sdk_tool("/usr/bin/false", &[]).unwrap_err();
    assert_eq!(refused.class(), exact_diag::Class::Environment);
    assert_eq!(
        run("/usr/bin/false", &[]).unwrap_err().class(),
        exact_diag::Class::Internal
    );
}

#[test]
fn terminating_an_exited_process_is_done_and_a_refused_signal_is_not() {
    // No process has this PID: the kernel's limit is far below it.
    assert!(terminate(i32::MAX - 1).is_ok());
    // The init process exists and refuses this user's signal.
    let refused = terminate(1).unwrap_err().to_string();
    assert!(refused.contains("Operation not permitted"), "{refused}");
}

#[test]
fn build_request_checks_the_plan_before_prebuilding() {
    const PREBUILD: &str = "catalogue preparation reached";
    fn prebuild_probe(_: bool) -> Result<PathBuf> {
        Err(PREBUILD.into())
    }

    let request = Request {
        verb: "build",
        host: Some("ios"),
        target: Some("hello".into()),
        flags: [
            ("simulator", true),
            ("development", false),
            ("reference", false),
        ]
        .into(),
        args: Default::default(),
        argv: Vec::new(),
        cwd: root(),
    };
    let refusing = root().join("apps/caltrain/app.contract");
    let accepted = root().join("apps/hello/app.contract");
    let refused = build_request_from(&request, &refusing, prebuild_probe);
    let [finding] = refused.findings.as_slice() else {
        panic!("{:?}", refused.findings);
    };
    assert!(
        finding
            .message
            .starts_with("iOS release cannot answer app-source calls from "),
        "{finding:?}"
    );
    let real = build_request_from(&request, &refusing, build::prepare_catalogue);
    assert_eq!(real.findings[0].message, finding.message);
    let staging = root().join(format!("target/build-admission-{}", std::process::id()));
    fs::create_dir(&staging).unwrap();
    fs::copy(
        accepted.with_file_name("app.json"),
        staging.join("app.json"),
    )
    .unwrap();
    let unsupported = staging.join("app.contract");
    fs::write(
        &unsupported,
        "component Hello\n  view\n    text \"Hello\" font-family=\"monospace\"\n",
    )
    .unwrap();
    let invalid = build_request_from(&request, &unsupported, prebuild_probe);
    fs::remove_dir_all(staging).unwrap();
    assert_eq!(
        invalid.findings[0].message,
        "UIKit cannot present font_family on plan node 0; remove those styles or add their scene and applier translation"
    );

    let prepared = build_request_from(&request, &accepted, prebuild_probe);
    assert_eq!(prepared.findings[0].message, PREBUILD);
}
