//! Every gate unit that runs a Cargo test suite fails when its package has a
//! failing test, in a scratch worktree of this repository's HEAD.
use super::*;

/// The first target file one of a command's `cargo test` steps compiles into
/// a test harness, and the module path that step's filter needs.
fn seed_site(units: &Units, check: &str, package: Option<&str>) -> Option<(String, Vec<String>)> {
    check.split("&&").find_map(|step| step_site(units, step.trim(), package))
}

fn step_site(units: &Units, step: &str, package: Option<&str>) -> Option<(String, Vec<String>)> {
    let words: Vec<&str> = step.split_whitespace().collect();
    if words.get(..2) != Some(&["cargo", "test"][..]) {
        return None;
    }
    let (mut named, mut lib, mut test, mut bin, mut filter, mut manifest) =
        (None, false, None, None, None, None);
    let mut rest = words[2..].iter();
    while let Some(word) = rest.next() {
        match *word {
            "--" => break,
            "-p" | "--package" => named = named.or(rest.next().copied()),
            "--lib" => lib = true,
            "--test" => test = rest.next().copied(),
            "--bin" => bin = rest.next().copied(),
            "--manifest-path" => manifest = rest.next().copied(),
            "--config" | "--features" | "--target-dir" | "-j" | "--jobs" | "--profile" => {
                rest.next();
            }
            flag if flag.starts_with('-') => {}
            positional => filter = filter.or(Some(positional)),
        }
    }
    let name = match (named, manifest) {
        (Some(name), _) => name.to_string(),
        (None, Some(manifest)) => {
            let directory = manifest.trim_end_matches("/Cargo.toml");
            units.packages.iter().find(|(_, p)| p.directory == directory)?.0.clone()
        }
        (None, None) => package?.to_string(),
    };
    // A target with `test = false` compiles no harness, so nothing seeded there runs.
    let targets: Vec<_> = units.packages.get(&name)?.targets.iter().filter(|t| t.test).collect();
    let is_lib = |t: &&&units::Target| t.kind.iter().any(|k| k.ends_with("lib"));
    let target = if let Some(test) = test {
        targets.iter().find(|t| t.name == test && t.kind == ["test"])
    } else if let Some(bin) = bin {
        targets.iter().find(|t| t.name == bin && t.kind == ["bin"])
    } else if lib {
        targets.iter().find(is_lib)
    } else {
        targets
            .iter()
            .find(is_lib)
            .or_else(|| targets.iter().find(|t| t.kind == ["test"]))
            .or_else(|| targets.iter().find(|t| t.kind == ["bin"]))
    }?;
    let modules = filter
        .map(|f| f.split("::").filter(|s| !s.is_empty()).map(str::to_string).collect())
        .unwrap_or_default();
    Some((target.src_path.clone(), modules))
}

// Returns every unit the census cannot seed and has no recorded exception for.
fn omissions(units: &Units, table: &str) -> Result<Vec<String>, String> {
    #[derive(Default, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Table {
        #[serde(default)]
        exemption: Vec<Row>,
    }
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Row {
        unit: String,
        reason: String,
    }
    let table: Table = toml::from_str(table).map_err(|e| e.to_string())?;
    let mut exempt = BTreeSet::new();
    for row in table.exemption {
        if row.reason.trim().is_empty() || !exempt.insert(row.unit) {
            return Err("seed exemptions need unique units and nonempty reasons".into());
        }
    }
    let unseeded: BTreeSet<_> = units
        .units
        .iter()
        .filter(|u| u.gate())
        .filter(|u| {
            u.package.is_some() || u.check.split("&&").any(|s| s.trim().starts_with("cargo "))
        })
        .filter(|u| seed_site(units, &u.check, u.package.as_deref()).is_none())
        .map(|u| u.id.clone())
        .collect();
    if !exempt.is_subset(&unseeded) {
        return Err(format!(
            "stale seed exemptions: {:?}",
            exempt.difference(&unseeded).collect::<Vec<_>>()
        ));
    }
    Ok(unseeded.difference(&exempt).cloned().collect())
}

#[test]
fn unseedable_cargo_units_require_a_named_reason() {
    let repo = Repo::new();
    repo.write("leaf/Cargo.toml", "[package]\nname = \"leaf\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[lib]\ntest = false\n");
    let units = repo.units();
    assert_eq!(omissions(&units, "").unwrap(), ["default:leaf"]);
    assert!(omissions(&units, "[[exemption]]\nunit = \"default:leaf\"\nreason = \"\"\n").is_err());
    assert!(omissions(
        &units,
        "[[exemption]]\nunit = \"default:leaf\"\nreason = \"No test harness.\"\n"
    )
    .unwrap()
    .is_empty());
}

#[test]
fn every_cargo_unit_has_a_seed_or_a_reason() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    let table =
        fs::read_to_string(root.join("loop/tables/seed-exemptions.toml")).unwrap_or_default();
    let missing = omissions(&units, &table).unwrap();
    assert!(missing.is_empty(), "unseedable units need a reason: {missing:?}");
}

#[test]
#[ignore = "builds the whole workspace in a scratch worktree; run by hand"]
fn seeded_failure_fails_every_cargo_unit() {
    let start = Instant::now();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    let scratch = tempfile::tempdir().unwrap();
    let tree = scratch.path().join("tree");
    let git = |directory: &std::path::Path, args: &[&str]| {
        let status = Command::new("git").args(args).current_dir(directory).status().unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&root, &["worktree", "add", "--detach", tree.to_str().unwrap(), "HEAD"]);
    let units = Units::load(&tree.canonicalize().unwrap(), None).unwrap();
    let table =
        fs::read_to_string(tree.join("loop/tables/seed-exemptions.toml")).unwrap_or_default();
    let mut survived = omissions(&units, &table).unwrap();
    let mut expected = Vec::new();
    for unit in units.units.iter().filter(|u| u.gate()) {
        let Some((file, modules)) = seed_site(&units, &unit.check, unit.package.as_deref()) else {
            continue;
        };
        let mut seed = String::from("\n#[cfg(test)]\nmod exact_seeded {\n");
        for module in &modules {
            seed.push_str(&format!("mod {module} {{\n"));
        }
        seed.push_str("#[test]\nfn seeded_failure() { panic!(\"seeded failure\"); }\n");
        seed.push_str(&"}\n".repeat(modules.len() + 1));
        let path = tree.join(&file);
        let text = fs::read_to_string(&path).unwrap();
        let name = format!("exact_seeded_{}", expected.len());
        fs::write(&path, text + &seed.replace("exact_seeded", &name)).unwrap();
        expected.push((
            unit.id.clone(),
            [vec![name], modules, vec!["seeded_failure".into()]].concat().join("::"),
        ));
    }
    let cache = tempfile::tempdir().unwrap();
    let verdict = gate(&GateOptions {
        root: tree.clone(),
        base: "HEAD".into(),
        cache: cache.path().into(),
        build_budget: Duration::from_secs(1200),
        budget: Duration::from_secs(3600),
        deny: None,
        all: true,
    });
    for (id, name) in &expected {
        let failure = verdict.failures.iter().find(|f| &f.unit == id);
        let seeded = failure.is_some_and(|f| saw_seed(&f.reason, name));
        if !seeded {
            survived.push(format!("{id}: {:?}", failure.map(|f| process::tail(&f.reason, 600))));
        }
    }
    git(&root, &["worktree", "remove", "--force", tree.to_str().unwrap()]);
    let seconds = start.elapsed().as_secs_f64();
    eprintln!("seeded {} units in {seconds:.0} s", expected.len());
    assert!(
        survived.is_empty(),
        "units that did not fail on their seeded test:\n{}",
        survived.join("\n")
    );
}

fn saw_seed(reason: &str, name: &str) -> bool {
    let mut summary = false;
    reason.lines().any(|line| {
        let trimmed = line.trim();
        if trimmed == format!("test {name} ... FAILED") || (summary && trimmed == name) {
            return true;
        }
        summary =
            trimmed == "failures:" || (summary && (trimmed.is_empty() || line.starts_with("    ")));
        false
    })
}

#[test]
fn census_refuses_another_seed_or_an_unrelated_failure() {
    let own = "exact_seeded_1::valid::seeded_failure";
    assert!(!saw_seed("exact_seeded_2::valid::seeded_failure", own));
    assert!(!saw_seed("the same command failed above", own));
    assert!(!saw_seed("error: unrelated build failure", own));
    assert!(!saw_seed(&format!("test {own} ... ok\ntest unrelated ... FAILED"), own));
    assert!(saw_seed(&format!("test {own} ... FAILED"), own));
}

#[test]
fn census_recognizes_a_failure_summary_after_the_progress_line_is_truncated() {
    let own = "exact_seeded_1::valid::seeded_failure";
    let later = "test unrelated ... ok\n".repeat(1000);
    let log =
        format!("test {own} ... FAILED\n{later}failures:\n\n    {own}\n\ntest result: FAILED\n");
    let tail = process::tail(&log, 12000);
    assert_eq!(tail.chars().count(), 12000);
    assert!(!tail.contains(&format!("test {own} ... FAILED")));
    assert!(saw_seed(&tail, own));
    let passed = format!("test {own} ... ok\n{later}diagnostic mentions {own}\n    {own}\nfailures:\n    unrelated\n\ntest result: FAILED\n");
    assert!(!saw_seed(&process::tail(&passed, 12000), own));
    assert!(!saw_seed(&format!("failures:\n    unrelated\n\ndiagnostic: {own}\n    {own}"), own));
    assert!(!saw_seed(&format!("failures:\n    prefix::{own}\n    {own}::suffix\n"), own));
}
