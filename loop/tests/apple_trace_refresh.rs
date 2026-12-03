#![cfg(target_os = "macos")]
mod support;

#[test]
fn apple_trace_refresh_records_only_successful_requested_rows() {
    let root = tempfile::tempdir().unwrap();
    support::isolate_cargo(root.path());
    let write = |path: &str, text: &str| {
        let path = root.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("Cargo.toml", "[package]\nname = 'trace-fixture'\nversion = '0.1.0'\n");
    write("src/lib.rs", "");
    write(".gitignore", "target/\n");
    write("target/shared/kept", "unchanged");
    let product = "target/shared/product";
    write(product, "before\n");
    let git =
        support::command("git").arg("-C").arg(root.path()).args(["init", "-q"]).output().unwrap();
    assert!(git.status.success());
    let row = "loop/tables/units/trace-fixture.toml";
    let check = "xcrun simctl list runtimes -j && echo result > target/shared/product";
    let declaration = |check: &str| {
        format!(
            "check = {check:?}\ngate = false\npaths = ['target']\nbuilds = 'fixture'\nexclusive = ['fixture']\nbuild_prepare = 'echo prepared > target/shared/prepared'\n"
        )
    };
    write(row, &declaration(check));
    let trace = "loop/src/hourly/apple-trace.json";
    let untouched = serde_json::json!({"id": "untouched", "command": "false", "writes": [], "provisional": true});
    let pending = serde_json::json!({
        "id": "trace-fixture", "command": check, "writes": [], "provisional": true
    });
    write(trace, &serde_json::json!([untouched, pending]).to_string());
    let timing = "loop/tables/recorded.jsonl";
    write(timing, "");
    for args in [
        vec!["add", "-A"],
        vec![
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture.invalid",
            "commit",
            "-qm",
            "Fixture",
        ],
    ] {
        assert!(support::command_in("git", root.path()).args(args).status().unwrap().success());
    }
    let refresh = || {
        let mut command = support::command_in(env!("CARGO_BIN_EXE_exact-loop"), root.path());
        command.args(["hourly", "refresh-apple-trace", "trace-fixture"]);
        command
    };

    let before = std::fs::read(root.path().join(trace)).unwrap();
    std::fs::remove_file(root.path().join(timing)).unwrap();
    let missing = refresh().output().unwrap();
    let stdout = String::from_utf8_lossy(&missing.stdout);
    assert!(!missing.status.success(), "{stdout}");
    assert!(stdout.contains(timing) && stdout.contains("neither exists"), "{stdout}");
    assert_eq!(std::fs::read(root.path().join(trace)).unwrap(), before);
    assert_eq!(std::fs::read(root.path().join(product)).unwrap(), b"before\n");
    write(timing, "");

    let output = refresh().output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    assert_eq!(std::fs::read(root.path().join(product)).unwrap(), b"result\n");
    let after = std::fs::read(root.path().join(trace)).unwrap();
    let mut rows: serde_json::Value = serde_json::from_slice(&after).unwrap();
    let recorded = rows[1].as_object_mut().unwrap().remove("recording").unwrap();
    assert_eq!(recorded.as_str().unwrap().len(), 64);
    assert_eq!(
        rows,
        serde_json::json!([untouched, {
            "id": "trace-fixture", "command": check,
            "build_prepare": "echo prepared > target/shared/prepared",
            "writes": ["target/shared/prepared", "target/shared/product"], "simctl": ["list"]
        }])
    );
    write(
        row,
        "check = 'cargo build --lib -p trace-fixture'\ngate = false\npaths = ['src']\nwarm = true\nexclusive = ['build-directory']\n",
    );
    let output = refresh().output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!output.status.success(), "{stdout}");
    assert!(stdout.contains("trace-fixture") && stdout.contains("capture did not run"), "{stdout}");
    assert_eq!(std::fs::read(root.path().join(trace)).unwrap(), after);

    write(row, &declaration("echo refused > target/shared/product && exit 7"));
    let output = refresh().output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("trace-fixture"));
    assert_eq!(std::fs::read(root.path().join(trace)).unwrap(), after);

    write(row, &declaration("echo ready > target/ready && exec sleep 10"));
    let mut child = refresh().stdout(std::process::Stdio::piped()).spawn().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let ready = root.path().join("target/ready");
    while !ready.exists() && std::time::Instant::now() < deadline {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let signaled = unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
    let output = child.wait_with_output().unwrap();
    assert!(ready.exists() && signaled == 0, "the recorder reached the running command");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("interrupted"));
    assert_eq!(std::fs::read(root.path().join(trace)).unwrap(), after);
}
