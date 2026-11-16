//! Arm D's rewrite, where it can be wrong: the text it makes for each shape,
//! the shapes it refuses, a differential run of each D program against a
//! hand-written S equivalent, and five seeded faults each refused.

use draft_tasks::accept::{self, Verdict};
use draft_tasks::draft::{plain, rewrite, Seed, CANNOT};
use draft_tasks::run::{attempt_seeded, Attempt};
use draft_tasks::tasks::{here, load, Arm, TASKS};

fn app(actions: &str) -> String {
    format!("component App\n  state n = 0\n  state m = 0\n  state out = \"\"\n  derive twice = n * 2\n{actions}  view\n    text out testId=\"out\"\n")
}

fn action_lines(text: &str) -> String {
    text.lines()
        .skip_while(|l| !l.starts_with("  action"))
        .take_while(|l| !l.starts_with("  view"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn each_shape_is_rewritten_as_stated() {
    let cases = [
        // A direct read takes the assigned expression; an update of itself reads the snapshot.
        ("  action go\n    n = n + 1\n    m = n * 3\n", "  action go\n    n = n + 1\n    m = ((n + 1)) * 3"),
        // A read in a `let`, and of the `let` later: the `let` is left as it is.
        ("  action go\n    n = 5\n    let k = n\n    m = k\n", "  action go\n    n = 5\n    let k = (5)\n    m = k"),
        // A read of a derive takes its body, substituted.
        ("  action go\n    n = 4\n    m = twice\n", "  action go\n    n = 4\n    m = ((4 * 2))"),
        // A write in an `if` is read after it as the branch's expression.
        (
            "  action go\n    if n > 2\n      n = 0\n    m = n\n",
            "  action go\n    if n > 2\n      n = 0\n    m = (((n > 2) ? 0 : n))",
        ),
        // `old(…)` becomes three spaces and its argument is not substituted.
        ("  action go\n    n = 1\n    m = old(n) + n\n", "  action go\n    n = 1\n    m =    (n) + (1)"),
        // A read in a condition.
        (
            "  action go\n    n = n + 1\n    if n == 3\n      out = \"three\"\n",
            "  action go\n    n = n + 1\n    if ((n + 1)) == 3\n      out = \"three\"",
        ),
    ];
    for (src, want) in cases {
        let text = app(src);
        let got = rewrite(&text, Seed::None).unwrap();
        assert_eq!(action_lines(&got), want, "from:\n{src}");
        assert_eq!(got.lines().count(), text.lines().count(), "lines kept");
    }
}

#[test]
fn plain_keeps_every_read_and_every_column() {
    let text = app("  action go\n    n = 1\n    m = old(n) + n\n");
    let p = plain(&text).unwrap();
    assert_eq!(action_lines(&p), "  action go\n    n = 1\n    m =    (n) + n");
    for (a, b) in text.lines().zip(p.lines()) {
        assert_eq!(a.len(), b.len());
    }
}

#[test]
fn each_shape_it_cannot_express_is_refused() {
    let cases = [
        (app("  action show\n    m = n\n  action go\n    n = 5\n    show()\n"), CANNOT[0]),
        (app("  action set\n    n = 5\n  action go\n    set()\n    m = n\n"), CANNOT[1]),
        (
            "component App\n  action noted(t: string)\n    copyText(t)\n  view\n    Item(tag=\"a\", onPick=noted)\n\ncomponent Item\n  props\n    tag: string\n    onPick: action\n  state label = \"\"\n  action press\n    onPick(tag)\n    label = tag\n  view\n    button label press=press testId=\"p\"\n".to_string(),
            CANNOT[2],
        ),
        (
            "component App\n  state k = 1\n  state n = 0\n  state items = [1, 2]\n  state out = \"\"\n  action go\n    n = k + 1\n    out = items.map((k) => k * n).join(\",\")\n  view\n    text out testId=\"out\"\n".to_string(),
            CANNOT[3],
        ),
        (format!("use Other from \"./other.contract\"\n{}", app("")), CANNOT[4]),
    ];
    for (text, why) in cases {
        assert_eq!(rewrite(&text, Seed::None), Err(why.to_string()), "{text}");
    }
    // A call that reads nothing the caller wrote, and a read before a call, are expressible.
    assert!(rewrite(&app("  action show\n    out = \"x\"\n  action go\n    n = 5\n    show()\n"), Seed::None).is_ok());
    assert!(rewrite(&app("  action set\n    n = 5\n  action go\n    m = n\n    set()\n"), Seed::None).is_ok());
}

/// The D programs with a hand-written S equivalent: the pairs under
/// `tests/pairs/`, and every task's two references.
fn pairs() -> Vec<(String, String, String, String, Vec<accept::Answer>)> {
    let mut out = Vec::new();
    let dir = here().join("tests/pairs");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().to_str()?.strip_suffix(".d.contract").map(str::to_string))
        .collect();
    names.sort();
    for n in names {
        let d = std::fs::read_to_string(dir.join(format!("{n}.d.contract"))).unwrap();
        let s = std::fs::read_to_string(dir.join(format!("{n}.s.contract"))).unwrap();
        out.push((n, d.clone(), s, d, Vec::new()));
    }
    for (id, _) in TASKS {
        let t = load(id).unwrap();
        out.push((id.to_string(), t.d, t.s, t.accept, t.answers));
    }
    out
}

#[test]
fn a_d_program_and_its_s_equivalent_give_the_same_results() {
    let mut differ = Vec::new();
    for (name, d, s, script, answers) in pairs() {
        let rewritten = rewrite(&d, Seed::None).unwrap();
        let (a, b) = (accept::observe(&rewritten, &script).unwrap(), accept::observe(&s, &script).unwrap());
        if a != b {
            let at = a.iter().zip(&b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
            differ.push(format!("{name}: line {at}: draft {:?}, snapshot {:?}", a.get(at), b.get(at)));
        }
        // The script's expectations hold for the rewrite and for the S program.
        for p in [&rewritten, &s] {
            assert_eq!(accept::run(p, &script, &answers).unwrap(), Verdict::Pass, "{name}");
        }
        // And the D program read under today's rule does not compute the same: the pair tests something.
        if !name.starts_with('0') && !name.starts_with('1') {
            let today = plain(&d).unwrap();
            assert_ne!(accept::observe(&today, &script).unwrap(), b, "{name}: the pair does not depend on the rule");
        }
    }
    assert!(differ.is_empty(), "{}", differ.join("\n"));
}

#[test]
fn every_seeded_fault_is_refused() {
    let dir = std::env::temp_dir().join(format!("draft-tasks-seeds-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let seeds = [Seed::BranchDropped, Seed::OldIgnored, Seed::DeriveSkipped, Seed::ThenOnly, Seed::CallsAllowed];
    let mut refused = Vec::new();
    for seed in seeds {
        let mut by = Vec::new();
        for (id, _) in TASKS {
            let t = load(id).unwrap();
            match attempt_seeded(&dir, Arm::D, &t, &t.d, seed).unwrap() {
                Attempt::Ran(_, Verdict::Pass) => {}
                _ => by.push(id.to_string()),
            }
        }
        for (name, d, s, script, _) in pairs().into_iter().filter(|p| !p.0.starts_with(['0', '1'])) {
            let same = rewrite(&d, seed)
                .ok()
                .map(|r| accept::observe(&r, &script).ok() == accept::observe(&s, &script).ok());
            if same != Some(true) {
                by.push(name);
            }
        }
        // The call refusals: a seed that lets a call through is caught there.
        let call = format!("component App\n  state n = 0\n  state m = 0\n  action show\n    m = n\n  action go\n    n = 5\n    show()\n  view\n    text \"x\"\n");
        if rewrite(&call, seed) != Err(CANNOT[0].to_string()) {
            by.push("call refusal".into());
        }
        refused.push((seed, by));
    }
    std::fs::remove_dir_all(&dir).ok();
    for (seed, by) in &refused {
        eprintln!("{seed:?} refused by {by:?}");
    }
    assert!(refused.iter().all(|(_, by)| !by.is_empty()), "{refused:?}");
}
