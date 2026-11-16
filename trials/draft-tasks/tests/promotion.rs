//! Arm E's build boundary, compared with the first half's scan.
use draft_tasks::{compile, run::{attempt, Attempt}, tasks::{load, Arm}};
use draft_reads::{analysis::Seed, population::walk_text};

fn app(decls: &str, body: &str) -> String {
    format!("component App\n  state n = 0\n  state m = 0\n{decls}  action go\n{body}  view\n    button \"go\" press=go testId=\"go\"\n")
}

#[test]
fn promotion_refuses_a_warning_and_preserves_its_fix_and_source() {
    let dir = std::env::temp_dir().join(format!("promotion-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let t = load("01").unwrap();
    // This seed changes an old-value binding into a read after its write.
    let bad = t.e.replace("    let was = count\n", "").replace("${was}", "${count}");
    let s = compile::build(&dir, &bad, None).unwrap();
    assert!(s.ok && s.output.contains(" warning [analyze-read-after-assign]"));
    let Attempt::Refused(e) = attempt(&dir, Arm::E, &t, &bad).unwrap() else { panic!("seed passed E") };
    assert!(!e.ok && e.ids == s.ids);
    assert_eq!(e.output, s.output.replace(" warning [analyze-read-after-assign] ", " error [analyze-read-after-assign] ") + compile::LET_FIX + "\n");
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
        ("derive", app("  derive d = n * 2\n", "    n = 1\n    m = d\n"), true, false),
        ("derive chain", app("  derive d = n * 2\n  derive e = d + 1\n", "    n = 1\n    m = e\n"), true, false),
        ("caller write, callee read", app("  action show\n    m = n\n", "    n = 1\n    show()\n"), true, true),
        ("callee write, caller read", app("  action inc\n    n = n + 1\n", "    inc()\n    m = n\n"), true, true),
        ("condition in callee", app("  action show\n    if n == 1\n      m = 2\n", "    n = 1\n    show()\n"), true, true),
        ("phase chain across call", app("  action show\n    if n == 2\n      m = n\n", "    if n == 1\n      n = 2\n    show()\n"), true, false),
        ("derive in callee condition", app("  derive d = n * 2\n  action show\n    if d == 2\n      m = 2\n", "    n = 1\n    show()\n"), true, false),
        ("read before write", app("", "    m = n\n    n = 1\n"), false, false),
        ("binding before write", app("", "    let was = n\n    n = 1\n    m = was\n"), false, false),
        ("unchanged record field", "shape R\n  a: number\n  b: number\n\n".to_owned() + &app("  state r = R(a=0, b=0)\n", "    r = R(r, a=1)\n    m = r.b\n"), true, false),
        ("exclusive arms", app("  state k = 0\n", "    if k == 1\n      n = 1\n    if k == 2\n      m = n\n"), true, false),
    ];
    let dir = std::env::temp_dir().join(format!("coverage-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut failures = Vec::new();
    for (name, program, flagged, warned) in fixtures {
        let acts = walk_text(&program, Seed::None).unwrap();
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
fn population_diagnostic_coverage() {
    use draft_reads::{analysis::Via, population, scan};
    use std::collections::BTreeSet;
    let census = scan::census(population::entries());
    let mut direct = BTreeSet::new();
    let mut missing = BTreeSet::new();
    for row in &census.rows {
        for flag in &row.act.found.flags {
            let site = population::at(&row.names, flag.read);
            if flag.via == Via::Direct { direct.insert(site.clone()); }
            if !census.warned.contains(&site) {
                missing.insert(format!("{site}: {:?}; {:?}; call={}; unchanged={}; exclusive={}; differs={}",
                    flag.via, flag.place, flag.across_call, flag.field_unchanged, flag.exclusive, flag.could_differ()));
            }
        }
    }
    population::unstage();
    let outside: Vec<_> = census.warned.difference(&direct).collect();
    let result = serde_json::json!({"direct_sites": direct.len(), "warned_sites": census.warned.len(),
        "direct_unwarned": direct.difference(&census.warned).collect::<Vec<_>>(),
        "warned_not_direct": outside, "silent_flags": missing, "warning_cap_entries": census.capped});
    println!("{result}");
    assert!(!direct.is_empty() && !census.warned.is_empty());
    assert!(outside.is_empty());
}
