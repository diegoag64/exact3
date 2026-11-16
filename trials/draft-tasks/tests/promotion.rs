//! Arm E's build boundary, compared with the first half's scan.
use draft_tasks::{compile, run::{attempt, Attempt}, tasks::{load, Arm}};
use draft_reads::{analysis::Seed, population};

fn app(decls: &str, body: &str) -> String {
    format!("component App\n  state n = 0\n  state m = 0\n{decls}  action go\n{body}  view\n    button \"go\" press=go testId=\"go\"\n")
}

#[test]
fn the_compiler_refuses_the_seed_and_preserves_its_fix_and_source() {
    let dir = std::env::temp_dir().join(format!("promotion-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let t = load("01").unwrap();
    // This seed changes an old-value binding into a read after its write.
    let bad = t.e.replace("    let was = count\n", "").replace("${was}", "${count}");
    let s = compile::build(&dir, &bad, None).unwrap();
    assert!(s.ok && s.output.contains(" warning [analyze-read-after-assign]"));
    let Attempt::Refused(e) = attempt(&dir, Arm::E, &t, &bad).unwrap() else { panic!("seed passed E") };
    assert!(!e.ok && e.ids == s.ids);
    assert!(e.output.contains("let next") && e.output.contains("let was"));
    assert!(!dir.join("app.plan").exists());
    assert!(compile::build_e(&dir, &t.e).unwrap().ok);
    assert!(dir.join("app.plan").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn diagnostic_coverage_and_silent_shapes_are_measured_against_the_scan() {
    let fixtures = [
        ("direct", app("", "    n = 1\n    m = n\n"), true, true),
        ("let", app("", "    n = 1\n    let next = n\n    m = next\n"), true, true),
        ("condition", app("", "    n = 1\n    if n == 1\n      m = 2\n"), true, true),
        ("derive", app("  derive d = n * 2\n", "    n = 1\n    m = d\n"), true, true),
        ("derive chain", app("  derive d = n * 2\n  derive e = d + 1\n", "    n = 1\n    m = e\n"), true, true),
        ("caller write, callee read", app("  action show\n    m = n\n", "    n = 1\n    show()\n"), true, true),
        ("callee write, caller read", app("  action inc\n    n = n + 1\n", "    inc()\n    m = n\n"), true, true),
        ("condition in callee", app("  action show\n    if n == 1\n      m = 2\n", "    n = 1\n    show()\n"), true, true),
        ("phase chain across call", app("  action show\n    if n == 2\n      m = n\n", "    if n == 1\n      n = 2\n    show()\n"), true, true),
        ("derive in callee condition", app("  derive d = n * 2\n  action show\n    if d == 2\n      m = 2\n", "    n = 1\n    show()\n"), true, true),
        ("read before write", app("", "    m = n\n    n = 1\n"), false, false),
        ("binding before write", app("", "    let was = n\n    n = 1\n    m = was\n"), false, false),
        ("unchanged record field", "shape R\n  a: number\n  b: number\n\n".to_owned() + &app("  state r = R(a=0, b=0)\n", "    r = R(r, a=1)\n    m = r.b\n"), true, false),
        ("exclusive arms", app("  state k = 0\n", "    if k == 1\n      n = 1\n    if k == 2\n      m = n\n"), true, false),
    ];
    let dir = std::env::temp_dir().join(format!("coverage-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut failures = Vec::new();
    for (name, program, flagged, warned) in fixtures {
        let file = contract_syntax::parse(&program).unwrap();
        let (acts, _) = population::actions(&file, &["fixture".into()], Seed::None);
        let scan = acts.iter().filter(|a| a.name == "go").any(|a| !a.found.flags.is_empty());
        let built = compile::build_e(&dir, &program).unwrap();
        let warning = built.ids.iter().any(|id| id == compile::READ_AFTER_ASSIGN);
        println!("{name}: scan={scan}, diagnostic={warning}, E build={}", built.ok);
        if scan != flagged || warning != warned || built.ok == warned {
            failures.push(format!("{name}: scan={scan}, diagnostic={warning}: {}", built.output));
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}


#[test]
fn repaired_programs_keep_the_original_snapshot_observations_and_scripts() {
    use contract_difftest::{observe, oracle, script};
    let originals: std::collections::BTreeMap<String, String> = serde_json::from_str(include_str!("../snapshot-preservation.json")).unwrap();
    let (mut scripts, mut baseline_failures) = (0, 0);
    for (name, source) in originals {
        let path = draft_reads::population::root().join(&name);
        let before = contract::testing::compile_snapshot_at(&source, &path).0.unwrap_or_else(|e| panic!("{name}: {e}"));
        let after = contract::compile_path(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        let tests = contract::tests(&source).unwrap();
        let mut cases = tests.iter().map(|t| script::test_case(&name, &source, None, t, Some(&before)).unwrap()).collect::<Vec<_>>();
        if cases.is_empty() { cases.push(contract_difftest::explore(&name, &std::fs::read_to_string(&path).unwrap(), Some(&path))); }
        for case in cases {
            let (old, old_data) = observe::run(before.clone(), oracle::Oracle::for_case(&before, &case.case), &case.case.events);
            let (new, new_data) = observe::run(after.clone(), oracle::Oracle::for_case(&after, &case.case), &case.case.events);
            assert_eq!(old, new, "{}", case.case.name);
            assert_eq!(old_data.map(|o| o.text()), new_data.map(|o| o.text()), "{name}");
            let prior = contract_difftest::expectations_on(&case, &before, &old);
            assert_eq!(prior, contract_difftest::expectations_on(&case, &after, &new));
            baseline_failures += usize::from(prior.is_err());
            scripts += 1;
        }
    }
    println!("preserved {scripts} scripts and oracle transcripts, including {baseline_failures} baseline expectation failures");
}
