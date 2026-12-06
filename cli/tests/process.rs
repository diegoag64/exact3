//! The binary: its exit status agrees with the envelope's verdict for every
//! verb, `--json` prints one envelope on stdout, and a refusal for a
//! terminal goes to stderr (LLP 1172.010 E6).

use std::process::Command;

#[test]
#[cfg(all(debug_assertions, unix))]
fn the_process_cli_does_not_link_module_startup() {
    let mut nm = if cfg!(target_os = "macos") {
        let mut command = Command::new("xcrun");
        command.arg("llvm-nm");
        command
    } else {
        Command::new("nm")
    };
    let symbols = nm
        .args(["--demangle", "--defined-only", env!("CARGO_BIN_EXE_exact")])
        .output()
        .unwrap();
    assert!(symbols.status.success(), "{:?}", symbols.stderr);
    let symbols = String::from_utf8_lossy(&symbols.stdout);
    assert!(
        symbols.contains("exact_session::startup::start_process"),
        "the binary's process startup should be visible in the symbol table"
    );
    let linked: Vec<_> = symbols
        .lines()
        .filter(|symbol| is_module_startup(symbol))
        .collect();
    assert!(linked.is_empty(), "module startup symbols: {linked:?}");
}

#[cfg(all(debug_assertions, unix))]
fn is_module_startup(symbol: &str) -> bool {
    symbol.contains("exact_session::carried::start_module")
        || symbol.contains("exact_session::origin::start_module")
}

#[test]
#[cfg(all(debug_assertions, unix))]
fn the_link_check_detects_both_module_starters_and_their_closures() {
    for starter in [
        "exact_session::carried::start_module",
        "exact_session::origin::start_module",
    ] {
        assert!(is_module_startup(starter));
        assert!(is_module_startup(&format!("{starter}::{{closure}}")));
        assert!(is_module_startup(&format!("{starter}::<Fixture>")));
    }
    assert!(!is_module_startup("exact_session::origin::start"));
}

fn exact(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_exact"))
        .args(args)
        .current_dir(env!("CARGO_TARGET_TMPDIR"))
        .output()
        .unwrap();
    let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
    (
        out.status.code().expect("exited, not killed"),
        text(out.stdout),
        text(out.stderr),
    )
}

#[test]
fn exit_status_agrees_with_the_verdict_for_every_verb() {
    let cases: &[(&[&str], i32, &str)] = &[
        (&["help"], 0, "pass"),
        (&["version"], 0, "pass"),
        (&["ops", "fix"], 0, "pass"),
        (&["explain", "cli.internal"], 0, "pass"),
        (&["fix", "no-such-records.json"], 2, "usage"),
        (&["explain", "nothing.here"], 2, "usage"),
        (&["version", "web"], 2, "usage"),
        (&["help", "deploy"], 2, "usage"),
        (&["ops", "--nope"], 2, "usage"),
        (&[], 2, "usage"),
        (&["fix", "--help"], 0, "pass"),
        (&["version", "ios", "--help"], 2, "usage"),
        (&["version", "extra", "--help"], 2, "usage"),
        (&["--help", "--bogus"], 2, "usage"),
        (&["-h", "extra"], 2, "usage"),
    ];
    for &(args, code, verdict) in cases {
        let mut with_json = args.to_vec();
        with_json.push("--json");
        let (status, stdout, _) = exact(&with_json);
        let envelope: serde_json::Value = serde_json::from_str(&stdout).unwrap();
        assert_eq!(
            (status, envelope["verdict"].as_str().unwrap()),
            (code, verdict),
            "exact {args:?}"
        );
        assert_eq!(envelope["exit_code"], code);
    }
}

#[test]
fn a_terminal_gets_results_on_stdout_and_refusals_on_stderr() {
    let (status, stdout, stderr) = exact(&["version"]);
    assert_eq!(status, 0);
    assert!(
        stdout.starts_with("exact 0.") && stderr.is_empty(),
        "{stdout}"
    );

    let (status, stdout, stderr) = exact(&["verison"]);
    assert_eq!(status, 2);
    assert!(stdout.is_empty());
    assert!(
        stderr.contains("error[cli.unknown-verb]") && stderr.contains("usage (exit 2)"),
        "{stderr}"
    );
}

#[test]
#[cfg(unix)]
fn an_argument_that_is_not_unicode_is_refused_in_an_envelope() {
    use std::os::unix::ffi::OsStrExt;
    let out = Command::new(env!("CARGO_BIN_EXE_exact"))
        .arg("explain")
        .arg(std::ffi::OsStr::from_bytes(b"cli.\xffid"))
        .arg("--json")
        .current_dir(env!("CARGO_TARGET_TMPDIR"))
        .output()
        .unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    let envelope: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("{e}: {stdout}{}", String::from_utf8_lossy(&out.stderr)));
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(envelope["findings"][0]["id"], "cli.argument-encoding");
    assert_eq!(envelope["receipt"]["argv"][2], "cli.\u{fffd}id");
}
