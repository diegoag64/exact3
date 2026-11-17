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
