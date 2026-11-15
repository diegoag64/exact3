use super::tests::setup;
use super::*;

#[test]
fn squash_uses_configured_operator_identity() {
    let (repo, options, _) = setup();
    repo.command(&[
        "git",
        "-c",
        "commit.gpgsign=false",
        "-c",
        "user.name=Candidate",
        "commit",
        "--amend",
        "--reset-author",
        "--no-edit",
        "-q",
    ]);
    repo.command(&["git", "config", "user.name", "Operator"]);
    let result = submit(&options);
    assert!(result.passed, "{result:?}");
    let identity = git(repo.directory.path(), &["show", "-s", "--format=%an|%cn", "main"]).unwrap();
    assert_eq!(identity, "Operator|Operator");
}
