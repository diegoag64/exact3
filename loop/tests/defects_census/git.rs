use super::LEDGER;
use std::{path::Path, process::Command};

pub fn previous_ledger(root: &Path) -> Result<Option<String>, String> {
    let head = git(root, &["rev-parse", "HEAD"])?;
    let head = head.trim();
    for trunk in ["refs/heads/main", "refs/remotes/origin/main"] {
        let Some(tip) = run_git(root, &["rev-parse", "--verify", "--quiet", trunk], true)? else {
            continue;
        };
        if tip.trim() == head {
            return landed_parent_ledger(root, head);
        }
        let Some(base) = run_git(root, &["merge-base", trunk, head], true)? else {
            continue;
        };
        if base.trim() != head {
            return ledger_at(root, base.trim());
        }
        if git(root, &["rev-list", "--first-parent", trunk])?.lines().any(|id| id == head) {
            return landed_parent_ledger(root, head);
        }
    }
    Err(format!(
        "revision {head} has no known trunk merge base; make main or origin/main available"
    ))
}

fn landed_parent_ledger(root: &Path, head: &str) -> Result<Option<String>, String> {
    let commit = git(root, &["cat-file", "commit", head])?;
    match commit
        .lines()
        .take_while(|line| !line.is_empty())
        .find_map(|line| line.strip_prefix("parent "))
    {
        Some(parent) => ledger_at(root, parent),
        None => Ok(None),
    }
}

fn ledger_at(root: &Path, revision: &str) -> Result<Option<String>, String> {
    if git(root, &["ls-tree", "--name-only", revision, "--", LEDGER])?.is_empty() {
        return Ok(None);
    }
    git(root, &["show", &format!("{revision}:{LEDGER}")]).map(Some)
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    run_git(root, args, false).map(Option::unwrap)
}

fn run_git(root: &Path, args: &[&str], allow_missing: bool) -> Result<Option<String>, String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|error| error.to_string())?;
    if allow_missing && output.status.code() == Some(1) {
        return Ok(None);
    }
    if !output.status.success() {
        return Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&output.stderr)));
    }
    String::from_utf8(output.stdout).map(Some).map_err(|error| error.to_string())
}

#[test]
fn defects_census_compares_to_candidate_base_and_landed_parent() {
    use super::Fixture;

    let fixture = Fixture::new();
    let root = fixture.0.path();
    let run = |args: &[&str]| git(root, args).unwrap();
    let commit = |message| {
        run(&["add", "--all"]);
        run(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            message,
        ]);
    };
    run(&["init", "-b", "main"]);
    std::fs::remove_file(root.join(LEDGER)).unwrap();
    commit("Start inventory");
    fixture.write(LEDGER, "rust = []\nweb = []\n");
    commit("Introduce ledger");
    let introduction = run(&["rev-parse", "HEAD"]);

    let base = "rust = []\nweb = []\n";
    run(&["branch", "candidate"]);
    fixture.write("web/tests/orphan.test.mjs", "// No launcher.\n");
    let growing = "rust = []\nweb = ['web/tests/orphan.test.mjs']\n";
    fixture.write(LEDGER, growing);
    commit("Add orphan");
    let check_growth = || {
        let previous = previous_ledger(root).unwrap();
        assert_eq!(fixture.findings(previous.as_deref()), [
            "defects/ignored-orphans.toml: web/tests/orphan.test.mjs: the ledger may only shrink; schedule the test",
        ]);
        assert_eq!(previous.as_deref(), Some(base));
    };
    check_growth();
    run(&["checkout", "--detach"]);
    run(&["branch", "-D", "main"]);
    run(&["branch", "main"]);
    run(&["checkout", "candidate"]);
    fixture.write("web/tests/orphan.test.mjs", "// No launcher.\n");
    fixture.write(LEDGER, growing);
    commit("Try the same growth on a candidate");
    check_growth();
    run(&["checkout", "--detach", introduction.trim()]);
    assert_eq!(previous_ledger(root).unwrap(), None);

    run(&["checkout", "--detach", "candidate"]);
    fixture.write("unrelated", "A later commit keeps the added ledger entry.\n");
    commit("Change a file outside the inventory");
    run(&["branch", "-D", "main"]);
    let head = run(&["rev-parse", "HEAD"]);
    assert_eq!(
        previous_ledger(root).unwrap_err(),
        format!(
            "revision {} has no known trunk merge base; make main or origin/main available",
            head.trim()
        )
    );
}
