//! Named arguments that take values: a declared option is never read as a value, and an
//! integer outside its row's range is refused by name. Building `exact` builds the session
//! helper `exact open` starts, beside it.
use serde_json::Value;
use std::path::Path;
use std::process::Command;

fn exact(args: &[&str]) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_exact"))
        .args(args)
        .current_dir(env!("CARGO_TARGET_TMPDIR"))
        .output()
        .unwrap();
    serde_json::from_slice(&out.stdout).unwrap()
}

/// The first finding's id and message.
fn refused(args: &[&str]) -> (String, String) {
    let e = exact(args);
    let first = &e["findings"][0];
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    (text(&first["id"]), text(&first["message"]))
}

#[test]
fn a_value_bearing_argument_refuses_a_declared_option_as_its_value() {
    let missing = "cli.missing-argument".to_string();
    for option in ["--json", "--strict", "-h", "--text"] {
        let (id, message) = refused(&["type", "title", "--text", option, "--json"]);
        let named = format!("`--text` needs a value; `{option}` is an option");
        assert_eq!((&id, &message), (&missing, &named), "{option}");
    }
    let inline = refused(&["type", "title", "--text=--json", "--json"]);
    assert_eq!(
        inline.0, "session.no-app",
        "an inline value is the value: {inline:?}"
    );
}

#[test]
fn an_integer_outside_its_range_is_refused_by_name() {
    let malformed = "cli.argument-malformed".to_string();
    let cases: &[(&[&str], &str)] = &[
        (
            &["wait", "list", "--shows", "Ideas", "--within", "-1"],
            "`--within` takes an integer from 0 to 86400000, not `-1`",
        ),
        (
            &["answer", "1", "--failed", "x", "--status", "70000"],
            "`--status` takes an integer from 100 to 599, not `70000`",
        ),
        (
            &["wait", "--settled", "-2", "--within", "10"],
            "`--settled` takes an integer from 0 to 9223372036854775807, not `-2`",
        ),
    ];
    for (args, message) in cases {
        let mut args = args.to_vec();
        args.push("--json");
        assert_eq!(refused(&args), (malformed.clone(), message.to_string()));
    }
}

#[test]
fn building_exact_builds_the_session_helper_beside_it() {
    let exact = Path::new(env!("CARGO_BIN_EXE_exact"));
    let helper = option_env!("CARGO_BIN_EXE_exact-session").map(Path::new);
    assert_eq!(helper.and_then(Path::parent), exact.parent());
    assert!(helper.is_some_and(Path::is_file), "{helper:?}");
}
