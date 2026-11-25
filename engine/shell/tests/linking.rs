#[path = "../../../tools/browser/cargo.rs"]
mod tools;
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
    let binaries = tools::artifacts(&mut build);
    let plan = contract::compile_path(&root.join("apps/hello/app.contract")).unwrap();
    let output = tempfile::tempdir().unwrap();
    let delivered = output.path().join("hello.plan");
    std::fs::write(&delivered, plan.encode()).unwrap();
    let mut failures = vec![];
    for name in ["shell-core-host", "core-host"] {
        let binary = binaries.get(name).unwrap_or_else(|| panic!("tool {name} is missing; run cargo build --release -p exact-engine-shell --examples"));
        assert!(Command::new(binary)
            .arg(&delivered)
            .status()
            .unwrap()
            .success());
        let nm = Command::new("nm").arg(binary).output().unwrap();
        assert!(nm.status.success());
        let symbols = String::from_utf8(nm.stdout).unwrap();
        let forbidden = [
            "exact_runner6runner6Runner",
            "exact_runner6runner6router",
            "exact_runner8instance10collection",
            "exact_runner8instance4list",
            "exact_runner6runner8canvas2d",
            "scroll_in_published_projection",
            "select_scroll_admission",
            "mounted_scroll",
        ];
        let reached: Vec<_> = forbidden
            .iter()
            .filter(|s| symbols.contains(**s))
            .copied()
            .collect();
        let stripped = output.path().join(format!("{name}-stripped"));
        std::fs::copy(binary, &stripped).unwrap();
        let mut strip = if std::env::consts::OS == "macos" {
            let mut command = Command::new("xcrun");
            command.arg("strip");
            command
        } else {
            Command::new("strip")
        };
        assert!(strip.arg(&stripped).status().unwrap().success());
        println!(
            "{name}: {} unstripped bytes, {} stripped bytes; reached {reached:?}",
            std::fs::metadata(binary).unwrap().len(),
            std::fs::metadata(&stripped).unwrap().len()
        );
        if name == "shell-core-host" && !reached.is_empty() {
            failures.extend(reached);
        }
    }
    assert!(failures.is_empty(), "copied code reached: {failures:?}");
}
