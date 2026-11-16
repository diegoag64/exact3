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
