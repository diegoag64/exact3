//! The draft rewrite and its comparison, where they can be wrong: the text
//! a rewrite makes, a difference the comparison must see, a sameness it must
//! not invent, and a probe that shows whether the action ran.

use draft_reads::analysis::Seed;
use draft_reads::population::{load, walk_text, Entry};
use draft_reads::rewrite::{observe, probe, rewrite};

const SRC: &str = "component App\n  state n = 0\n  state m = 0\n  state k = 0\n  derive d = n * 2\n  action go\n    n = 1\n    m = d + n\n  action other\n    k = 7\n  view\n    column\n      text `${m} ${k}` testId=\"out\"\n      button \"go\" press=go testId=\"go\"\n";

fn parts() -> (contract_syntax::File, Vec<draft_reads::analysis::Flag>) {
    let e = Entry {
        source: "fixture",
        alias: None,
        name: "fixture".into(),
        path: None,
        text: SRC.into(),
    };
    let (file, _) = load(&e).unwrap();
    let acts = walk_text(SRC, Seed::None).unwrap();
    let go = acts.into_iter().find(|a| a.name == "go").unwrap();
    (file, go.found.flags)
}

#[test]
fn a_rewrite_binds_each_write_and_reads_the_binding() {
    let (file, flags) = parts();
    let out = rewrite(SRC, &file, "App", "go", &flags).unwrap();
    assert!(
        out.contains("    let dr4ft1 = 1\n    n = dr4ft1\n    let dr4ft2 = (dr4ft1 * 2) + dr4ft1\n    m = dr4ft2\n"),
        "{out}"
    );
    assert!(out.contains("    k = 7\n"), "another action changed: {out}");
}

#[test]
fn the_comparison_sees_a_difference_and_invents_none() {
    let (file, flags) = parts();
    let draft = rewrite(SRC, &file, "App", "go", &flags).unwrap();
    let before = observe("fixture", SRC, None).unwrap();
    assert_eq!(
        before,
        observe("fixture", SRC, None).unwrap(),
        "one program, two runs"
    );
    assert_ne!(
        before,
        observe("fixture", &draft, None).unwrap(),
        "m is 0 before, 3 after"
    );
}

#[test]
fn a_probe_shows_whether_the_action_ran() {
    let (file, _) = parts();
    let before = observe("fixture", SRC, None).unwrap();
    let tapped = probe(SRC, &file, "App", "go").unwrap();
    assert_ne!(
        before,
        observe("fixture", &tapped, None).unwrap(),
        "go is tapped by the exploration"
    );
    let untapped = probe(SRC, &file, "App", "other").unwrap();
    assert_eq!(
        before,
        observe("fixture", &untapped, None).unwrap(),
        "nothing presses other"
    );
}

#[test]
fn a_read_through_a_call_is_refused() {
    let src = "component App\n  state n = 0\n  state m = 0\n  action show\n    m = n\n  action go\n    n = 5\n    show()\n  view\n    button \"go\" press=go testId=\"go\"\n";
    let e = Entry {
        source: "fixture",
        alias: None,
        name: "fixture".into(),
        path: None,
        text: src.into(),
    };
    let (file, _) = load(&e).unwrap();
    let go = walk_text(src, Seed::None)
        .unwrap()
        .into_iter()
        .find(|a| a.name == "go")
        .unwrap();
    assert!(rewrite(src, &file, "App", "go", &go.found.flags).is_err());
}
