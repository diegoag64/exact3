use serde::Deserialize;
use std::{collections::BTreeSet, fs, path::Path};

#[derive(Deserialize)]
struct Lock {
    package: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    version: String,
    source: Option<String>,
}

fn registry_packages(lock: &str) -> BTreeSet<(String, String, String)> {
    toml::from_str::<Lock>(lock)
        .expect("parse Cargo.lock")
        .package
        .into_iter()
        .filter_map(|p| {
            let source = p.source.filter(|source| source.starts_with("registry+"))?;
            Some((p.name, p.version, source))
        })
        .collect()
}

fn unpinned(checks: &str, root: &str, gpu: &str) -> Vec<String> {
    let mut allowed = registry_packages(root);
    allowed.extend(registry_packages(gpu));
    registry_packages(checks)
        .difference(&allowed)
        .map(|(name, version, source)| format!("{name} {version} ({source})"))
        .collect()
}

fn locks() -> [String; 3] {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    ["Cargo.lock", "../../Cargo.lock", "../../gpu/Cargo.lock"].map(|path| {
        let path = dir.join(path);
        fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
    })
}

#[test]
fn checks_use_only_existing_registry_versions() {
    let [checks, root, gpu] = locks();
    let extra = unpinned(&checks, &root, &gpu);
    assert!(
        extra.is_empty(),
        "reuse registry versions from the root or GPU lock:\n{}",
        extra.join("\n")
    );
}

#[test]
fn seeded_new_registry_version_is_refused() {
    let [mut checks, root, gpu] = locks();
    checks.push_str(
        r#"
[[package]]
name = "serde"
version = "1.999.999"
source = "registry+https://github.com/rust-lang/crates.io-index"
"#,
    );
    assert_eq!(
        unpinned(&checks, &root, &gpu),
        ["serde 1.999.999 (registry+https://github.com/rust-lang/crates.io-index)"]
    );
}
