use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

#[test]
fn session_and_app_dependencies_do_not_reach_the_build_driver() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
    let output = Command::new(env!("CARGO"))
        .args([
            "metadata",
            "--offline",
            "--no-deps",
            "--format-version=1",
            "--manifest-path",
        ])
        .arg(&root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: Value = serde_json::from_slice(&output.stdout).unwrap();
    let packages: BTreeMap<_, _> = metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["name"].as_str().unwrap(), p))
        .collect();
    for root in ["exact-session-ios", "exact-session-host", "caltrain"] {
        let mut pending = vec![root];
        let mut visited = BTreeSet::new();
        while let Some(name) = pending.pop() {
            if visited.insert(name) {
                if let Some(package) = packages.get(name) {
                    pending.extend(
                        package["dependencies"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .filter(|dependency| dependency["kind"].is_null())
                            .map(|dependency| dependency["name"].as_str().unwrap()),
                    );
                }
            }
        }
        assert!(
            visited.contains("contract"),
            "{root} must exercise the compiler dependency"
        );
        assert!(
            !visited.contains("exact-js-ts-build"),
            "{root} pulls in the TypeScript build driver"
        );
    }
}
