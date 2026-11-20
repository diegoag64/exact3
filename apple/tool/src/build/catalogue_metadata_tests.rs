use super::*;

#[test]
fn dispatched_test_loader_prefix_leaves_explicit_overrides_keyed() {
    let workspace = root();
    let directory = workspace.join("target/hourly/prebuilt-artifacts/debug/deps");
    let executable = directory.join("catalogue-test");
    let sysroot = workspace.join("toolchain");
    let overrides = |paths: &[&Path], binary: &Path| {
        let value = std::env::join_paths(paths).unwrap();
        loader_overrides(&workspace, &sysroot, &value, Some(binary))
    };
    assert!(overrides(&[&directory, Path::new("")], &executable).is_empty());
    let caller = workspace.join("caller-libraries");
    assert_eq!(
        overrides(&[&directory, &caller], &executable),
        [caller.clone()]
    );
    assert_eq!(
        overrides(&[&caller, Path::new("")], &workspace.join("catalogue-test")),
        [caller, PathBuf::new()]
    );
}

#[test]
fn release_metadata_refuses_resolution_overrides() {
    let release = include_str!("../../release.toml");
    let tool_roots = [Path::new(""), Path::new("")];
    assert_eq!(config_bypass(release.as_bytes(), tool_roots, true), None);
    let seed = format!("paths = [\"alternate\"]\n{release}");
    assert_eq!(
        config_bypass(seed.as_bytes(), tool_roots, true),
        Some("release configuration may change Cargo metadata")
    );
}

#[test]
fn metadata_follows_recipe_override_and_classifies_its_local_source() {
    let directory = root()
        .join("target")
        .join(format!("archive-metadata-{}", std::process::id()));
    let _cleanup = prebuilt::Building(directory.clone());
    let workspace = directory.join("workspace");
    let override_path = directory.join("override");
    for path in [&workspace, &override_path] {
        fs::create_dir_all(path.join("src")).unwrap();
        fs::write(path.join("src/lib.rs"), "").unwrap();
    }
    let manifest = workspace.join("Cargo.toml");
    fs::write(&manifest, "[workspace]\n[package]\nname='archive-metadata'\nversion='0.0.0'\nedition='2021'\n[dependencies]\nitoa='=1.0.18'\n").unwrap();
    fs::write(
        override_path.join("Cargo.toml"),
        "[package]\nname='itoa'\nversion='1.0.18'\nedition='2021'\n",
    )
    .unwrap();
    let config = directory.join("recipe.toml");
    fs::write(
        &config,
        format!("paths = [{:?}]\n", override_path.to_str().unwrap()),
    )
    .unwrap();
    let mut recipe = strings(&["--manifest-path", manifest.to_str().unwrap()]);
    let mut lock = strings(&["generate-lockfile", "--offline"]);
    lock.extend(recipe.clone());
    run("cargo", &lock).unwrap();
    let registry = cargo_metadata(&recipe).unwrap();
    assert!(registry
        .packages
        .iter()
        .any(|p| p.name == "itoa" && p.source.is_some()));
    recipe.extend(strings(&["--config", config.to_str().unwrap()]));
    let overridden = cargo_metadata(&recipe).unwrap();
    let dependency = overridden
        .packages
        .iter()
        .find(|p| p.name == "itoa")
        .unwrap();
    assert_eq!(dependency.manifest_path, override_path.join("Cargo.toml"));
    assert!(dependency.source.is_none());
    assert!(local_path(&workspace, &dependency.manifest_path).is_none());
}
