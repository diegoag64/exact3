use std::{path::Path, process::Command};
#[test]
#[ignore = "builds and measures optimized host binaries"]
fn core_hello_links_no_copied_runner_or_optional_subsystem() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut build = Command::new("cargo");
    build.current_dir(&root).args([
        "build",
        "-p",
        "exact-engine-shell",
        "-p",
        "exact-engine-interim",
        "--release",
        "--examples",
        "--config",
        "profile.release.lto=\"fat\"",
        "--config",
        "profile.release.opt-level=\"z\"",
        "--config",
        "profile.release.strip=false",
    ]);
    for p in ["exact-kernel", "exact-runner", "taffy"] {
        build.args([
            "--config",
            &format!("profile.release.package.{p}.opt-level=3"),
        ]);
    }
    assert!(build.status().unwrap().success());
    let plan = contract::compile_path(&root.join("apps/hello/app.contract")).unwrap();
    let delivered = root.join("target/shell-host-hello.plan");
    std::fs::write(&delivered, plan.encode()).unwrap();
    let mut failures = vec![];
    for name in ["shell-core-host", "core-host"] {
        let binary = root.join(format!("target/release/examples/{name}"));
        assert!(Command::new(&binary)
            .arg(&delivered)
            .status()
            .unwrap()
            .success());
        let nm = Command::new("nm").arg(&binary).output().unwrap();
        assert!(nm.status.success());
        let symbols = String::from_utf8(nm.stdout).unwrap();
        let forbidden = [
            "exact_runner6runner6Runner",
            "exact_runner6runner6router",
            "exact_runner8instance10collection",
            "exact_runner8instance4list",
            "exact_runner6runner8canvas2d",
        ];
        let reached: Vec<_> = forbidden
            .iter()
            .filter(|s| symbols.contains(**s))
            .copied()
            .collect();
        let stripped = root.join(format!("target/{name}-pass7-stripped"));
        std::fs::copy(&binary, &stripped).unwrap();
        assert!(Command::new("xcrun")
            .arg("strip")
            .arg(&stripped)
            .status()
            .unwrap()
            .success());
        println!(
            "{name}: {} unstripped bytes, {} stripped bytes; reached {reached:?}",
            std::fs::metadata(&binary).unwrap().len(),
            std::fs::metadata(&stripped).unwrap().len()
        );
        if name == "shell-core-host" && !reached.is_empty() {
            failures.extend(reached);
        }
    }
    assert!(failures.is_empty(), "copied code reached: {failures:?}");
}
