//! The walk's acceptance: each class, positive and negative, as a whole
//! program the compiler accepts, through the census's own path
//! (`population::walk_text`); and each seeded fault refused by them.

use draft_reads::analysis::Seed;
use draft_reads::population::walk_text;
use draft_reads::scan::describe;
use std::collections::BTreeSet;

const VIEW: &str = "  view\n    button \"go\" press=go testId=\"go\"\n";

/// (name, program, the action `go`'s findings).
fn fixtures() -> Vec<(&'static str, String, Vec<&'static str>)> {
    let app = |decls: &str, body: &str| format!("component App\n{decls}  action go\n{body}{VIEW}");
    vec![
        (
            "direct read after write",
            app("  state n = 0\n  state m = 0\n", "    n = 1\n    m = n\n"),
            vec!["n direct assign(m) sure differs"],
        ),
        ("read before write", app("  state n = 0\n  state m = 0\n", "    m = n\n    n = 1\n"), vec![]),
        (
            "through a derive",
            app("  state n = 0\n  state m = 0\n  derive d = n * 2\n", "    n = 1\n    m = d\n"),
            vec!["n derive(d) assign(m) sure differs"],
        ),
        (
            "through a derive of a derive",
            app("  state n = 0\n  state m = 0\n  derive d = n * 2\n  derive e = d + 1\n", "    n = 1\n    m = e\n"),
            vec!["n derive(e) assign(m) sure differs"],
        ),
        (
            "a derive of another slot",
            app("  state n = 0\n  state k = 0\n  state m = 0\n  derive d = k * 2\n", "    n = 1\n    m = d\n"),
            vec![],
        ),
        (
            "through a child's derive",
            "component App\n  view\n    Kid()\n\ncomponent Kid\n  state k = 0\n  state j = 0\n  derive kk = k + 1\n  action go\n    k = 5\n    j = kk\n  view\n    button \"go\" press=go testId=\"go\"\n".into(),
            vec!["k child-derive(kk) assign(j) sure differs"],
        ),
        (
            "in a condition",
            app("  state n = 0\n  state m = 0\n", "    n = 1\n    if n == 1\n      m = 2\n"),
            vec!["n direct condition sure,in-condition differs"],
        ),
        (
            "after a write in a branch",
            app("  state n = 0\n  state m = 0\n  state c = true\n", "    if c\n      n = 1\n    m = n\n"),
            vec!["n direct assign(m) may differs"],
        ),
        (
            "after a write in both arms",
            app(
                "  state n = 0\n  state m = 0\n  state c = true\n",
                "    if c\n      n = 1\n    else\n      n = 2\n    m = n\n",
            ),
            vec!["n direct assign(m) sure differs"],
        ),
        (
            "a write excluded by the read's test",
            app(
                "  state n = 0\n  state m = 0\n  state k = 0\n",
                "    if k == 1\n      n = 1\n    if k == 2\n      m = n\n",
            ),
            vec!["n direct assign(m) may exclusive"],
        ),
        (
            "a write excluded by one of several literals",
            "component App\n  state r = 0\n  action move(dr: number)\n    r = r + dr\n  action go(k: string)\n    if k == \"ArrowDown\" or k == \"Enter\"\n      move(1)\n    if k == \"ArrowUp\"\n      move(-1)\n  view\n    button \"go\" press=go(\"Enter\") testId=\"go\"\n".into(),
            vec!["r direct assign(r) may,call exclusive", "double r may", "self-updates 1"],
        ),
        (
            "a test the action changes excludes nothing",
            app(
                "  state n = 0\n  state m = 0\n  state k = 0\n",
                "    if k == 1\n      n = 1\n      k = 2\n    if k == 2\n      m = n\n",
            ),
            vec!["k direct condition may,in-condition differs", "n direct assign(m) may differs"],
        ),
        (
            "inside a callback",
            app(
                "  state n = 0\n  state xs = [1, 2]\n",
                "    n = 1\n    xs = xs.map((x) => x + n)\n",
            ),
            vec!["n direct assign(xs) sure,callback differs", "self-updates 1"],
        ),
        (
            "a callback parameter shadows the slot",
            app("  state n = 0\n  state xs = [1, 2]\n", "    n = 1\n    xs = xs.map((n) => n + 1)\n"),
            vec!["self-updates 1"],
        ),
        ("an update of itself", app("  state n = 0\n", "    n = n + 1\n"), vec!["self-updates 1"]),
        (
            "two updates of itself",
            app("  state n = 0\n", "    n = n + 1\n    n = n + 1\n"),
            vec!["n direct assign(n) sure differs", "self-updates 1", "double n sure"],
        ),
        ("two writes", app("  state n = 0\n", "    n = 1\n    n = 2\n"), vec!["double n sure"]),
        (
            "a callee's write, read by the caller",
            "component App\n  state n = 0\n  state m = 0\n  action inc\n    n = n + 1\n  action go\n    inc()\n    m = n\n"
                .to_string()
                + VIEW,
            vec!["n direct assign(m) sure,call differs", "self-updates 1"],
        ),
        (
            "the caller's write, read by a callee",
            "component App\n  state n = 0\n  state m = 0\n  action show\n    m = n\n  action go\n    n = 5\n    show()\n"
                .to_string()
                + VIEW,
            vec!["n direct assign(m) sure,call differs"],
        ),
        (
            "a callee that reads what nothing wrote",
            "component App\n  state n = 0\n  state m = 0\n  action show\n    m = n\n  action go\n    show()\n".to_string()
                + VIEW,
            vec![],
        ),
        (
            "an unread let",
            app("  state n = 0\n", "    n = 1\n    let t = n\n"),
            vec!["n direct let(t) sure dead"],
        ),
        (
            "a read let",
            app("  state n = 0\n  state m = 0\n", "    n = 1\n    let t = n\n    m = t\n"),
            vec!["n direct let(t) sure differs"],
        ),
        (
            "an overwritten write",
            app("  state n = 0\n  state m = 0\n", "    n = 1\n    m = n\n    m = 5\n"),
            vec!["n direct assign(m) sure dead", "double m sure"],
        ),
        (
            "a field the copy left as it was",
            format!(
                "shape S\n  a: number\n  b: number\n\n{}",
                app("  state s = S(a=0, b=0)\n  state m = 0\n", "    s = S(s, a=1)\n    m = s.b\n")
            ),
            vec!["s direct assign(m) sure unchanged", "self-updates 1"],
        ),
        (
            "a field the copy replaced",
            format!(
                "shape S\n  a: number\n  b: number\n\n{}",
                app("  state s = S(a=0, b=0)\n  state m = 0\n", "    s = S(s, a=1)\n    m = s.a\n")
            ),
            vec!["s direct assign(m) sure differs", "self-updates 1"],
        ),
        (
            "an effect's argument",
            app("  state n = 0\n", "    n = 1\n    copyText(`${n}`)\n"),
            vec!["n direct effect(copyText) sure differs"],
        ),
    ]
}

fn mismatches(seed: Seed) -> Vec<String> {
    let mut out = Vec::new();
    for (name, src, want) in fixtures() {
        let acts = match walk_text(&src, seed) {
            Ok(a) => a,
            Err(e) => {
                out.push(format!("{name}: not a program: {e}"));
                continue;
            }
        };
        let got: BTreeSet<String> = acts
            .iter()
            .filter(|a| a.name == "go")
            .flat_map(describe)
            .collect();
        let want: BTreeSet<String> = want.iter().map(|s| s.to_string()).collect();
        if got != want {
            out.push(format!("{name}: got {got:?}, want {want:?}"));
        }
    }
    out
}

#[test]
fn every_class_is_classified() {
    let m = mismatches(Seed::None);
    assert!(m.is_empty(), "\n{}", m.join("\n"));
}

#[test]
fn every_seeded_fault_is_refused() {
    for seed in [
        Seed::NoDerives,
        Seed::JoinUnion,
        Seed::OneFrame,
        Seed::WriteFirst,
        Seed::NoExclusion,
    ] {
        let m = mismatches(seed);
        assert!(!m.is_empty(), "{seed:?} passed every fixture");
        println!("{seed:?}: refused by {} fixtures, first: {}", m.len(), m[0]);
    }
}
