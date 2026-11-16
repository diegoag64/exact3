mod support;
use support::{exact, Scratch};
#[test]
fn state_and_presented_cli() {
    let scratch = Scratch::new("wait-conditions");
    let app = scratch.0.join("app");
    support::copy_app(&app);
    let run = |words: &[&str]| exact(&app, words).unwrap();
    assert_eq!(run(&["open", "/notes/1"])["verdict"], "pass");
    let state = |expr: &str| run(&["wait", "--state", expr, "--within", "0"]);
    let hold = state("draft == \"\"");
    eprintln!("engine state hold: {hold}");
    assert_eq!(hold["verdict"], "pass");
    let arithmetic = state("(1 + 2) == 3");
    assert!(
        arithmetic["result"]["held"]
            .as_str()
            .unwrap()
            .contains("left = 3"),
        "{arithmetic}"
    );
    let miss = state("draft == \"ready\"");
    eprintln!("engine state miss: {miss}");
    assert_eq!(miss["findings"][0]["id"], "session.wait-missed");
    let message = miss["findings"][0]["message"].as_str().unwrap();
    assert!(
        message.contains("false") && message.contains("ready") && message.contains("left"),
        "{message}"
    );
    for (expr, wanted) in [
        ("draft", "string"),
        ("undeclaredName == true", "undeclaredName"),
    ] {
        let refusal = state(expr);
        eprintln!("engine state refusal: {refusal}");
        assert_eq!(refusal["findings"][0]["id"], "session.refused");
        assert!(refusal["findings"][0]["message"]
            .as_str()
            .unwrap()
            .contains(wanted));
    }
    assert_eq!(
        run(&["type", "title", "--text", "ready"])["verdict"],
        "pass"
    );
    assert_eq!(state("draft == \"ready\"")["verdict"], "pass");
    // `title` reads the `detail` resource: a state wait reads state and derives of state.
    let resource = state("title == \"ready\"");
    assert_eq!(
        resource["findings"][0]["id"], "session.refused",
        "{resource}"
    );
    assert!(resource["findings"][0]["message"]
        .as_str()
        .unwrap()
        .contains("`detail` is a resource"));
    assert_eq!(run(&["clock", "+5"])["verdict"], "pass");
    assert_eq!(run(&["clock", "settle"])["verdict"], "pass");
    assert_eq!(
        state("draft == \"ready\" && draftOf != \"\"")["verdict"],
        "pass"
    );
    let hold = run(&["wait", "--presented", "--within", "0"]);
    eprintln!("engine presented hold: {hold}");
    assert_eq!(hold["verdict"], "pass");
    assert!(hold["result"]["held"]
        .as_str()
        .unwrap()
        .contains("presented equals applied"));
    let miss = run(&["wait", "999999", "--presented", "--within", "0"]);
    eprintln!("engine presented miss: {miss}");
    assert_eq!(miss["findings"][0]["id"], "session.wait-missed");
    for name in ["engine", "applied", "presented"] {
        assert!(miss["findings"][0]["message"]
            .as_str()
            .unwrap()
            .contains(name));
    }
    let refusal = run(&["wait", "invalid", "--presented", "--within", "0"]);
    eprintln!("engine presented refusal: {refusal}");
    assert_eq!(
        refusal["findings"][0]["id"],
        "session.conflicting-arguments"
    );
    assert_eq!(run(&["show"])["verdict"], "pass");
    run(&["close"]);
}
