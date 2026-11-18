use super::*;
use crate::test_environment::{command, command_in, isolate_cargo};
use crate::units::Units;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// A temporary repository with three small crates; `app` depends on `leaf`.
pub(crate) struct Repo {
    pub(crate) directory: tempfile::TempDir,
    pub(crate) cache: tempfile::TempDir,
}

const PASSING: &str =
    "pub fn value() -> u8 { 1 }\n#[test] fn valid() { assert_eq!(value(), 1); }\n";
const FAILING: &str =
    "pub fn value() -> u8 { 1 }\n#[test] fn valid() { assert_eq!(value(), 2, \"fixture failure\"); }\n";

impl Repo {
    pub(crate) fn new() -> Self {
        let repo =
            Self { directory: tempfile::tempdir().unwrap(), cache: tempfile::tempdir().unwrap() };
        fs::write(repo.cache.path().join("deny.txt"), "# fixture categories\n").unwrap();
        repo.write(".gitignore", "target/\n");
        isolate_cargo(repo.directory.path());
        isolate_cargo(repo.cache.path());
        repo.write(
            "Cargo.toml",
            "[workspace]\nmembers = [\"leaf\", \"app\", \"spare\"]\nresolver = \"2\"\n",
        );
        for name in ["leaf", "app", "spare"] {
            let dependency =
                if name == "app" { "[dependencies]\nleaf = { path = \"../leaf\" }\n" } else { "" };
            repo.write(
                &format!("{name}/Cargo.toml"),
                &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{dependency}"),
            );
            repo.write(&format!("{name}/src/lib.rs"), PASSING);
        }
        repo.command(&["git", "init", "-q", "-b", "main"]);
        repo.command(&["git", "config", "user.name", "Fixture"]);
        repo.command(&["git", "config", "user.email", "fixture.invalid"]);
        repo.command(&["cargo", "generate-lockfile", "--offline"]);
        repo.commit();
        repo
    }

    pub(crate) fn write(&self, path: &str, value: &str) {
        let path = self.directory.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let value = if path.extension().is_some_and(|e| e == "toml") {
            value
                .split("[[")
                .map(|part| {
                    if regex::Regex::new(r"(?m)^check\s*=").unwrap().is_match(part)
                        && !part.contains("measured_ms")
                    {
                        regex::Regex::new(r"(?m)^budget_ms\s*=\s*([0-9]+)$")
                            .unwrap()
                            .replace_all(part, "budget_ms = $1\nmeasured_ms = $1")
                            .into_owned()
                    } else {
                        part.into()
                    }
                })
                .collect::<Vec<_>>()
                .join("[[")
        } else {
            value.into()
        };
        fs::write(path, value).unwrap();
    }

    pub(crate) fn command(&self, args: &[&str]) {
        let output = command_in(args[0], self.directory.path())
            .args(&args[1..])
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {}", String::from_utf8_lossy(&output.stderr));
    }

    pub(crate) fn commit(&self) {
        self.command(&["git", "add", "."]);
        self.command(&[
            "git",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "Fixture inputs hold.",
        ]);
    }

    pub(crate) fn options(&self) -> GateOptions {
        GateOptions {
            root: self.directory.path().into(),
            cache: self.cache.path().into(),
            base: "main".into(),
            build_budget: Duration::from_secs(1200),
            budget: Duration::from_secs(60),
            deny: Some(self.cache.path().join("deny.txt")),
            all: false,
            remeasure: None,
            build_files: crate::gate::BUILD_FILES,
        }
    }

    fn gate(&self) -> Verdict {
        gate(&self.options())
    }

    fn units(&self) -> Units {
        Units::load(&self.directory.path().canonicalize().unwrap(), None).unwrap()
    }

    pub(crate) fn receipts(&self) -> usize {
        fs::read_dir(self.cache.path().join("receipts")).map_or(0, |d| d.count())
    }
}

fn ran(verdict: &Verdict) -> Vec<(&str, bool)> {
    verdict.passed_units.iter().map(|p| (p.unit.as_str(), p.reused)).collect()
}

fn failed(verdict: &Verdict) -> Vec<&str> {
    verdict.failures.iter().map(|f| f.unit.as_str()).collect()
}

fn selected(units: &Units, changed: &[&str]) -> (Vec<String>, Vec<String>, bool) {
    let changed: BTreeSet<String> = changed.iter().map(|s| s.to_string()).collect();
    let selection =
        units.select(&changed, |p| p.ends_with(".md") || p.starts_with("prose/"), false, None);
    let name = |i: &usize| units.units[*i].id.clone();
    (
        selection.gate.iter().map(name).collect(),
        selection.hourly.iter().map(|(i, _)| name(i)).collect(),
        selection.widened.is_some(),
    )
}

#[test]
fn a_failing_test_fails_the_gate_and_earns_no_receipt() {
    let repo = Repo::new();
    repo.write("leaf/src/lib.rs", FAILING);
    for _ in 0..2 {
        let verdict = repo.gate();
        assert!(!verdict.passed);
        assert_eq!(failed(&verdict), ["default:leaf"], "{verdict:?}");
        assert!(verdict.failures[0].reason.contains("fixture failure"));
        assert_eq!(verdict.hourly[0].unit, "default:app");
        assert_eq!(repo.receipts(), 0);
    }
}

#[test]
fn a_pass_is_reused_until_its_package_input_changes() {
    let repo = Repo::new();
    repo.write("leaf/src/lib.rs", &format!("{PASSING}// edited\n"));
    let first = repo.gate();
    assert!(first.passed, "{first:?}");
    assert_eq!(ran(&first), [("default:leaf", false)]);
    assert_eq!(repo.receipts(), 1);
    let second = repo.gate();
    assert_eq!(ran(&second), [("default:leaf", true)]);
    repo.write("leaf/notes.txt", "untracked\n");
    let third = repo.gate();
    assert!(third.passed, "{third:?}");
    let mut units = ran(&third);
    units.sort();
    assert_eq!(units, [("default:leaf", false)]);
}

#[test]
fn a_unit_that_writes_into_the_tree_fails_the_run() {
    let repo = Repo::new();
    repo.write(
        "loop/tables/units.toml",
        "[[unit]]\ncheck = \"printf '// written' >> leaf/src/lib.rs\"\ngate = true\nbudget_ms = 1000\npackage = \"leaf\"\npaths = [\"leaf\"]\n",
    );
    repo.commit();
    repo.write("leaf/src/lib.rs", &format!("{PASSING}// edited\n"));
    let verdict = repo.gate();
    assert!(failed(&verdict).contains(&"tree-changed"), "{verdict:?}");
    let reason = &verdict.failures.iter().find(|f| f.unit == "tree-changed").unwrap().reason;
    assert!(reason.contains("leaf/src/lib.rs"), "{reason}");
    assert_eq!(repo.receipts(), 0);
}

#[test]
fn a_revision_failure_does_not_stop_the_units() {
    let repo = Repo::new();
    repo.write("leaf/src/lib.rs", FAILING);
    repo.write("leaf/notes.txt", &["/", "Users/fixture/notes\n"].concat());
    let verdict = repo.gate();
    let units = failed(&verdict);
    assert!(units.contains(&"revision:home-path"), "{verdict:?}");
    assert!(units.contains(&"default:leaf"), "{verdict:?}");
}

#[test]
fn an_overrun_stops_the_group_and_writes_no_receipt() {
    let repo = Repo::new();
    let pid = repo.cache.path().join("child.pid");
    repo.write(
        "loop/tables/units.toml",
        &format!(
            "[[unit]]\ncheck = \"sleep 30 & echo $! > {}; wait\"\ngate = true\nbudget_ms = 1000\npaths = [\"data\"]\n[[unit]]\ncheck = \"true\"\ngate = true\nbudget_ms = 1000\npaths = [\"data\"]\n",
            pid.display()
        ),
    );
    repo.write("data/table.txt", "rows\n");
    repo.commit();
    repo.write("data/table.txt", "changed rows\n");
    let mut options = repo.options();
    options.budget = Duration::from_millis(10);
    let verdict = crate::gate::gate_with(&options, |root, command, _| {
        let mut output = process::shell_until(root, command, || {
            fs::read_to_string(&pid).is_ok_and(|s| s.trim().parse::<i32>().is_ok())
        })?;
        output.elapsed_ms = 10;
        Ok(output)
    });
    assert!(
        verdict.failures.iter().any(|f| f.reason.starts_with("budget-exceeded:")),
        "{verdict:?}"
    );
    assert!(!verdict.not_started.is_empty(), "{verdict:?}");
    assert_eq!(repo.receipts(), 0);
    let child: i32 = fs::read_to_string(&pid).unwrap().trim().parse().unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    // Signal 0 probes for the background child the unit started.
    while unsafe { libc::kill(child, 0) } == 0 {
        assert!(Instant::now() < deadline, "the unit's background child survived");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn copy_tables_accept_measurements_and_refuse_a_check_without_a_tier() {
    let repo = Repo::new();
    repo.write(
        "copied/fixture.toml",
        "[[copy]]\npath = \"leaf\"\nfrom = \"fixture\"\noracle = \"fixture\"\ncheck = \"cargo test -p leaf\"\ngate = true\nbudget_ms = 1000\npackage = \"leaf\"\nmeasured_seconds = 1.5\n[copy.timing]\nwarm = [1, 2]\n",
    );
    let units = repo.units();
    let ids: Vec<_> = units.units.iter().map(|u| u.id.as_str()).collect();
    assert_eq!(ids, ["copied/fixture.toml#copy[0]", "default:app", "default:spare"]);
    repo.write("copied/fixture.toml", "[[copy]]\npath = \"leaf\"\ncheck = \"true\"\n");
    let error = Units::load(repo.directory.path(), None).err().unwrap();
    assert!(error.contains("copied/fixture.toml#copy[0]") && error.contains("no gate"), "{error}");
    repo.write(
        "copied/fixture.toml",
        "[[copy]]\npath = \"leaf\"\ncheck = \"true\"\ngate = true\nbudget_ms = 1000\n",
    );
    let error = Units::load(repo.directory.path(), None).err().unwrap();
    assert!(error.contains("needs paths or package"), "{error}");
    repo.write("loop/tables/units.toml", "[[unit]]\ncheck = \"true\"\ngate = false\ntier = 1\n");
    repo.write("copied/fixture.toml", "");
    let error = Units::load(repo.directory.path(), None).err().unwrap();
    assert!(error.contains("unknown key \"tier\""), "{error}");
    let verdict = repo.gate();
    assert_eq!(failed(&verdict), ["discovery"], "{verdict:?}");
}

#[test]
fn selection_follows_paths_and_widens_on_what_is_unknown() {
    let repo = Repo::new();
    repo.write(
        "copied/fixture.toml",
        "[[copy]]\npath = \"spare\"\ncheck = \"cargo test -p spare --lib\"\ngate = false\npackage = \"spare\"\n",
    );
    repo.write(
        "loop/tables/units.toml",
        "[[unit]]\ncheck = \"cargo test -p app\"\ngate = true\nbudget_ms = 1000\npackage = \"app\"\nblock_on_dependency_change = true\n[[unit]]\ncheck = \"true\"\ngate = true\nbudget_ms = 1000\npaths = [\"data\"]\n",
    );
    repo.write("data/table.txt", "rows\n");
    let units = repo.units();
    let app = "loop/tables/units.toml#unit[0]";
    let data = "loop/tables/units.toml#unit[1]";
    let spare = "copied/fixture.toml#copy[0]";
    assert_eq!(selected(&units, &[]), (vec![], vec![], false));
    assert_eq!(
        selected(&units, &["leaf/src/lib.rs"]),
        (vec![app.into(), "default:leaf".into()], vec![], false)
    );
    assert_eq!(selected(&units, &["data/table.txt"]), (vec![data.into()], vec![], false));
    assert_eq!(selected(&units, &["spare/src/lib.rs"]), (vec![], vec![spare.into()], false));
    assert_eq!(selected(&units, &["copied/fixture.toml"]), (vec![], vec![spare.into()], false));
    assert_eq!(selected(&units, &["notes.md", "prose/plan.txt"]), (vec![], vec![], false));
    assert_eq!(selected(&units, &["scripts/AGENTS.md"]), (vec![], vec![], false));
    for unknown in ["Cargo.lock", "scripts/gate", "elsewhere/file.txt", ".gitignore"] {
        let (gate, _, widened) = selected(&units, &[unknown]);
        assert!(widened, "{unknown}");
        assert_eq!(gate, [app, data, "default:leaf"], "{unknown}");
    }
    // Without a blocking declaration the dependent is listed hourly, not run.
    repo.write("loop/tables/units.toml", "");
    repo.write("copied/fixture.toml", "");
    let units = repo.units();
    assert_eq!(
        selected(&units, &["leaf/src/lib.rs"]),
        (vec!["default:leaf".into()], vec!["default:app".into()], false)
    );
}

#[test]
fn undeclared_rust_and_build_inputs_are_revision_findings() {
    let repo = Repo::new();
    repo.write("spare/data.txt", "data\n");
    repo.write(
        "leaf/src/lib.rs",
        &format!("{PASSING}pub const DATA: &str = include_str!(\"../../spare/data.txt\");\n"),
    );
    repo.write("app/build.rs", "fn main() {}\n");
    let options =
        checks::CheckOptions { root: repo.directory.path().into(), range: None, deny: None };
    let report = checks::check(&options).unwrap();
    let found: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.category == "undeclared-input")
        .map(|f| (f.file.as_str(), f.line))
        .collect();
    assert_eq!(found, [("app/build.rs", 1), ("leaf/src/lib.rs", 3)], "{report:?}");
    repo.write(
        "loop/tables/units.toml",
        "[[unit]]\ncheck = \"cargo test -p leaf\"\ngate = true\nbudget_ms = 1000\npackage = \"leaf\"\npaths = [\"spare/data.txt\"]\n[[unit]]\ncheck = \"cargo test -p app\"\ngate = true\nbudget_ms = 1000\npackage = \"app\"\npaths = [\"app\"]\n",
    );
    let report = checks::check(&options).unwrap();
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.file == "app/build.rs" && f.category == "undeclared-input"),
        "{report:?}"
    );
    let table = fs::read_to_string(repo.directory.path().join("loop/tables/units.toml")).unwrap();
    for outside in ["spare/data.txt", "."] {
        repo.write(
            "loop/tables/units.toml",
            &table.replace("paths = [\"app\"]", &format!("paths = [{outside:?}]")),
        );
        let report = checks::check(&options).unwrap();
        assert!(!report.findings.iter().any(|f| f.category == "undeclared-input"), "{report:?}");
    }
    // The declared input now selects the unit that reads it.
    let (gate, _, _) = selected(&repo.units(), &["spare/data.txt"]);
    assert!(gate.contains(&"loop/tables/units.toml#unit[0]".to_string()), "{gate:?}");
}

#[test]
fn the_cheapest_measured_unit_runs_first() {
    let repo = Repo::new();
    repo.write(
        "loop/tables/units.toml",
        "[[unit]]\ncheck = \"true # slower\"\ngate = true\nbudget_ms = 1000\nmeasured_ms = 1000\npaths = [\"leaf\"]\n[[unit]]\ncheck = \"true\"\ngate = true\nbudget_ms = 1000\nmeasured_ms = 100\npaths = [\"leaf\"]\n",
    );
    repo.write("leaf/src/lib.rs", &format!("{PASSING}// edited\n"));
    let mut options = repo.options();
    options.budget = Duration::from_millis(60_000);
    assert!(
        crate::gate::gate_with(&options, |_, command, _| Ok(process::Output {
            success: true,
            timed_out: false,
            code: Some(0),
            log: String::new(),
            elapsed_ms: if command == "true" { 1 } else { 100 },
            cpu_ms: if command == "true" { 1 } else { 100 },
        }))
        .passed
    );
    repo.write("leaf/src/lib.rs", &format!("{PASSING}// edited again\n"));
    let verdict = gate(&options);
    let order: Vec<_> = verdict.passed_units.iter().map(|p| p.command.as_str()).collect();
    assert_eq!(order[0], "true", "{verdict:?}");
}

#[test]
fn hourly_runs_everything_and_records_each_exit() {
    let repo = Repo::new();
    repo.write("Cargo.toml", "[workspace]\nmembers = [\"leaf\"]\nresolver = \"2\"\n");
    repo.write(
        "loop/tables/units.toml",
        "[[unit]]\ncheck = \"exit 3\"\ngate = false\npaths = [\"leaf\"]\n",
    );
    repo.commit();
    let (record, path) = hourly::hourly(repo.directory.path(), repo.cache.path()).unwrap();
    assert!(path.exists());
    assert!(!record.passed);
    let exits: Vec<_> = record.commands.iter().map(|c| (c.command.as_str(), c.exit_code)).collect();
    assert_eq!(exits[0], ("cargo test --workspace --no-fail-fast", Some(0)));
    assert!(exits.contains(&("exit 3", Some(3))), "{exits:?}");
    assert!(exits.contains(&("cargo test -p leaf", Some(0))), "{exits:?}");
}

mod day_two;
pub(crate) mod seeded;

#[test]
fn a_tree_change_stops_before_a_consumer_or_restorer_and_keeps_prior_receipts() {
    let repo = Repo::new();
    repo.write(
        "loop/tables/units.toml",
        r#"[[unit]]
check = "true"
gate = true
budget_ms = 1000
package = "leaf"
paths = ["leaf"]
[[unit]]
check = "printf '// changed' >> leaf/src/lib.rs"
gate = true
budget_ms = 1000
package = "leaf"
paths = ["leaf"]
[[unit]]
check = "test -s leaf/src/lib.rs"
gate = true
budget_ms = 1000
package = "leaf"
paths = ["leaf"]
[[unit]]
check = "git restore leaf/src/lib.rs"
gate = true
budget_ms = 1000
package = "leaf"
paths = ["leaf"]
"#,
    );
    repo.commit();
    repo.write("leaf/note.txt", "edit\n");
    let verdict = repo.gate();
    assert!(failed(&verdict).contains(&"tree-changed"), "{verdict:?}");
    assert_eq!(verdict.not_started.len(), 2, "{verdict:?}");
    assert_eq!(repo.receipts(), 1);
}

#[test]
fn index_flags_and_sparse_checkout_are_refused_with_fixes() {
    for (flag, clear) in
        [("--assume-unchanged", "--no-assume-unchanged"), ("--skip-worktree", "--no-skip-worktree")]
    {
        let repo = Repo::new();
        repo.command(&["git", "update-index", flag, "leaf/src/lib.rs"]);
        repo.write("leaf/src/lib.rs", FAILING);
        let verdict = repo.gate();
        assert!(!verdict.passed, "{flag}: {verdict:?}");
        assert!(
            verdict
                .failures
                .iter()
                .any(|f| f.reason.contains(clear) && f.reason.contains("leaf/src/lib.rs")),
            "{verdict:?}"
        );
        assert_eq!(repo.receipts(), 0);
    }
    let repo = Repo::new();
    repo.command(&["git", "config", "core.sparseCheckout", "true"]);
    let verdict = repo.gate();
    assert!(
        verdict.failures.iter().any(|f| f.reason.contains("git sparse-checkout disable")),
        "{verdict:?}"
    );
}

#[test]
fn staging_identical_inputs_invalidates_a_receipt_and_an_unmerged_index_refuses() {
    let repo = Repo::new();
    repo.write(
        "loop/tables/units.toml",
        r#"[[unit]]
check = "! git ls-files --error-unmatch leaf/untracked.txt 2>/dev/null"
gate = true
budget_ms = 1000
package = "leaf"
"#,
    );
    repo.commit();
    repo.write("leaf/untracked.txt", "input\n");
    let first = repo.gate();
    assert!(first.passed, "{first:?}");
    assert!(repo.gate().passed_units[0].reused);
    repo.command(&["git", "add", "leaf/untracked.txt"]);
    let staged = repo.gate();
    assert!(!staged.passed && staged.cost.units_run == 1, "{staged:?}");
    assert_eq!(failed(&staged), ["loop/tables/units.toml#unit[0]"], "{staged:?}");
    // Construct an unmerged index without touching the working bytes.
    let root = repo.directory.path();
    let blob =
        crate::process::capture(root, &["git", "rev-parse", "HEAD:leaf/src/lib.rs"], &[], None)
            .unwrap();
    let info = repo.cache.path().join("index-info");
    fs::write(
        &info,
        format!(
            "0 {}\tleaf/src/lib.rs\n100644 {} 1\tleaf/src/lib.rs\n",
            "0".repeat(40),
            blob.trim()
        ),
    )
    .unwrap();
    repo.command(&["sh", "-c", &format!("git update-index --index-info < {}", info.display())]);
    let conflicted = repo.gate();
    assert!(!conflicted.passed, "{conflicted:?}");
    assert!(
        conflicted
            .failures
            .iter()
            .any(|f| f.reason.contains("unmerged") || f.reason.contains("merge")),
        "{conflicted:?}"
    );
}

#[test]
fn hourly_prepare_exit_zero_cannot_skip_the_check() {
    let repo = Repo::new();
    repo.write("Cargo.toml", "[workspace]\nmembers = [\"leaf\"]\nresolver = \"2\"\n");
    repo.write(
        "loop/tables/units.toml",
        "[[unit]]\nprepare = \"exit 0\"\ncheck = \"exit 7\"\ngate = false\npaths = [\"leaf\"]\n",
    );
    repo.commit();
    let (record, _) = hourly::hourly(repo.directory.path(), repo.cache.path()).unwrap();
    assert!(!record.passed, "{record:?}");
    assert!(
        record.commands.iter().any(|c| !c.units.is_empty() && c.exit_code == Some(7)),
        "{record:?}"
    );
}

#[test]
fn multiline_includes_report_the_macro_line() {
    let repo = Repo::new();
    repo.write("spare/data.txt", "input\n");
    for macro_name in ["include_str", "include_bytes", "include"] {
        repo.write(
            "leaf/src/lib.rs",
            &format!("// input\n{macro_name}!(\n    \"../../spare/data.txt\"\n);\n"),
        );
        let report = checks::check(&checks::CheckOptions {
            root: repo.directory.path().into(),
            range: None,
            deny: None,
        })
        .unwrap();
        assert!(
            report.findings.iter().any(|f| f.category == "undeclared-input"
                && f.file == "leaf/src/lib.rs"
                && f.line == 2),
            "{macro_name}: {report:?}"
        );
    }
}

#[test]
fn discovery_and_revision_helpers_are_outside_the_test_budget() {
    let repo = Repo::new();
    repo.write("generated.txt", "ok\n");
    repo.write(
        "loop/tables/revision.toml",
        "[[generator]]\nname = \"same\"\ncommand = [\"true\"]\noutputs = [\"generated.txt\"]\n",
    );
    repo.write(
        "loop/tables/units.toml",
        "[[unit]]\ncheck = \"true\"\ngate = true\nbudget_ms = 1000\npackage = \"leaf\"\n",
    );
    repo.commit();
    repo.write("leaf/edit.txt", "edit\n");
    let mut options = repo.options();
    options.budget = Duration::from_millis(2);
    let verdict = crate::gate::gate_with(&options, |_, _, budget| {
        assert_eq!(budget, Duration::from_millis(2));
        Ok(process::Output {
            success: true,
            timed_out: false,
            code: Some(0),
            log: String::new(),
            elapsed_ms: 1,
            cpu_ms: 1,
        })
    });
    assert!(verdict.passed, "{verdict:?}");
    assert_eq!(verdict.cost.test_seconds, 0.001);
    for phase in ["tree_id", "discovery", "cargo_metadata", "revision_checks", "verification"] {
        assert!(verdict.overhead_seconds[phase] > 0.0, "{verdict:?}");
    }
}

#[test]
fn even_an_empty_or_reused_run_cannot_pass_after_its_budget() {
    let repo = Repo::new();
    repo.write("leaf/src/lib.rs", &format!("{PASSING}// edited\n"));
    assert!(repo.gate().passed);
    let mut options = repo.options();
    options.budget = Duration::ZERO;
    let verdict = gate(&options);
    assert!(
        !verdict.passed
            && verdict
                .failures
                .iter()
                .any(|f| f.unit == "budget-exceeded" || f.reason.contains("budget-exceeded")),
        "{verdict:?}"
    );
}

#[test]
#[ignore = "subprocess entry for signal cleanup"]
fn signal_child_gate() {
    let root = std::env::var_os("LOOP_SIGNAL_ROOT").unwrap().into();
    let cache = PathBuf::from(std::env::var_os("LOOP_SIGNAL_CACHE").unwrap());
    let verdict = gate(&GateOptions {
        root,
        base: "main".into(),
        deny: Some(cache.join("deny.txt")),
        cache,
        build_budget: Duration::from_secs(1200),
        budget: Duration::from_secs(60),
        all: false,
        remeasure: None,
        build_files: crate::gate::BUILD_FILES,
    });
    println!("{}", serde_json::to_string(&verdict).unwrap());
    std::process::exit(if verdict.passed { 0 } else { 1 });
}

#[test]
fn interrupt_and_terminate_reap_the_active_group_without_receipts() {
    for revision in [false, true] {
        for signal in [libc::SIGINT, libc::SIGTERM] {
            let repo = Repo::new();
            let pid = repo.cache.path().join("group.pid");
            repo.write("loop/tables/units.toml", &format!("[[unit]]\ncheck = \"echo $$$$ > {}; sleep 40 & wait\"\ngate = true\nbudget_ms = 1000\npackage = \"leaf\"\n", pid.display()).replace("$$$$", "$$"));
            if revision {
                repo.write(
                    "loop/tables/units.toml",
                    "[[unit]]\ncheck = \"true\"\ngate = true\nbudget_ms = 1000\npackage = \"leaf\"\n",
                );
                repo.write("generated.txt", "output\n");
                repo.write("loop/tables/revision.toml", &format!("[[generator]]\nname = \"interrupt\"\ncommand = [\"sh\", \"-c\", \"echo $$$$ > {}; sleep 40 & wait\"]\noutputs = [\"generated.txt\"]\n", pid.display()).replace("$$$$", "$$"));
            }
            repo.commit();
            repo.write("leaf/edit.txt", "edit\n");
            let mut child = command(std::env::current_exe().unwrap())
                .args(["--ignored", "--exact", "tests::signal_child_gate", "--nocapture"])
                .env("LOOP_SIGNAL_ROOT", repo.directory.path())
                .env("LOOP_SIGNAL_CACHE", repo.cache.path())
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(60);
            let group = loop {
                if let Some(group) =
                    fs::read_to_string(&pid).ok().and_then(|s| s.trim().parse::<i32>().ok())
                {
                    break group;
                }
                if Instant::now() > deadline {
                    child.kill().unwrap();
                    child.wait().unwrap();
                    panic!("the gate did not publish the fixture process group");
                }
                std::thread::sleep(Duration::from_millis(10));
            };
            unsafe {
                libc::kill(child.id() as i32, signal);
            }
            let status = child.wait().unwrap();
            let alive = unsafe { libc::kill(group, 0) } == 0;
            // Clean up only the recorded group if the pre-fix gate abandoned it.
            if alive {
                unsafe {
                    libc::kill(-group, libc::SIGKILL);
                }
            }
            assert!(!alive, "signal {signal} abandoned the recorded process group");
            assert!(!status.success());
            assert_eq!(repo.receipts(), 0);
        }
    }
}

#[test]
fn failing_prepare_reports_its_command_even_when_shared() {
    let repo = Repo::new();
    repo.write(
        "loop/tables/units.toml",
        &"[[unit]]\nprepare = \"exit 7\"\ncheck = \"exit 0\"\ngate = true\nbudget_ms = 1000\npaths = [\"leaf\"]\n"
            .repeat(2),
    );
    let verdict = repo.gate();
    let failures: Vec<_> = verdict.failures.iter().filter(|f| f.unit.contains("#unit[")).collect();
    assert_eq!(failures.len(), 2, "{verdict:?}");
    assert!(failures.iter().all(|f| f.command == "exit 7"), "{verdict:?}");
}

mod followup;

mod lock;

mod budgets;
pub(crate) mod receipts;

mod controls;

mod build_directory;

#[cfg(debug_assertions)]
mod work_law;

mod environment;
