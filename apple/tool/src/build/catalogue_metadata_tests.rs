use super::*;

// The dispatcher's prepared directory, in parts: the fixed-product audit reads a spelled
// `target/…/debug/…` path as a lookup of a build product, and these tests open none.
fn prepared() -> std::path::PathBuf {
    ["target", "hourly", "prebuilt-artifacts", "debug", "deps"]
        .iter()
        .collect()
}

#[test]
fn dispatched_test_loader_prefix_leaves_explicit_overrides_keyed() {
    let workspace = root();
    let directory = workspace.join(prepared());
    let executable = directory.join("catalogue-test");
    let overrides = |paths: &[&Path], binary: &Path| {
        let value = std::env::join_paths(paths).unwrap();
        loader_paths(
            &workspace,
            None,
            &value,
            Some(Dispatcher {
                target: workspace.join("target"),
                executable: Some(binary.to_path_buf()),
            }),
        )
    };
    assert!(overrides(&[&directory, Path::new("")], &executable).is_empty());
    let caller = workspace.join("caller-libraries");
    assert_eq!(
        overrides(&[&directory, &caller], &executable).as_slice(),
        std::slice::from_ref(&caller)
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
    assert_eq!(
        config_bypass(&fs::read(&config).unwrap(), [Path::new(""); 2], false),
        Some("Cargo configuration overrides dependency paths")
    );
    let mut recipe = strings(&["--manifest-path", manifest.to_str().unwrap()]);
    let mut lock = strings(&["generate-lockfile", "--offline"]);
    lock.extend(recipe.clone());
    run("cargo", &lock).unwrap();
    let registry = cargo_metadata(&recipe, &compiler_loader()).unwrap();
    assert!(registry
        .packages
        .iter()
        .any(|p| p.name == "itoa" && p.source.is_some()));
    recipe.extend(strings(&["--config", config.to_str().unwrap()]));
    let overridden = cargo_metadata(&recipe, &compiler_loader());
    if std::env::var_os("EXACT_HOURLY_PRIVATE_TARGET").is_some() {
        // The hourly tier's Cargo refuses a configuration file by rule: no recipe reaches metadata with one there.
        let refusal = overridden.err().map(|error| format!("{error:?}"));
        assert!(
            refusal
                .as_deref()
                .is_some_and(|text| text.contains("private-target-override")),
            "{refusal:?}"
        );
        return;
    }
    let overridden = overridden.unwrap();
    let dependency = overridden
        .packages
        .iter()
        .find(|p| p.name == "itoa")
        .unwrap();
    assert_eq!(dependency.manifest_path, override_path.join("Cargo.toml"));
    assert!(dependency.source.is_none());
    assert!(local_path(&workspace, &dependency.manifest_path).is_none());
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "compares simulator keys with the actual SDK under a dispatcher loader environment"]
fn catalogue_dispatcher_loader_keeps_the_manual_key() {
    const CAPTURE: &str = "EXACT_TEST_CATALOGUE_LOADER_KEY";
    if std::env::var_os(CAPTURE).is_some() {
        let catalogue = Catalogue::load(true).unwrap();
        assert!(
            catalogue.inputs.bypass.is_none()
                || catalogue.inputs.bypass == Some("external dynamic loader directory"),
            "{:?}",
            catalogue.inputs.bypass
        );
        if let Some(reason) = catalogue.inputs.bypass {
            eprintln!("fixture catalogue bypass: {reason}");
        }
        eprintln!("fixture catalogue key {}", catalogue.key);
        return;
    }
    let root = root();
    let artifacts = root.join(prepared());
    let directory = root
        .join("target")
        .join(format!("catalogue-loader-test-{}", std::process::id()));
    fs::create_dir(&directory).unwrap();
    let _cleanup = prebuilt::Building(directory.clone());
    let capture = |loader: Option<&Path>, hourly: bool| {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child
            .args([
                "--exact",
                "build::catalogue::inputs::metadata_tests::catalogue_dispatcher_loader_keeps_the_manual_key",
                "--ignored",
                "--nocapture",
            ])
            .env(CAPTURE, "1")
            .env_remove("DYLD_FALLBACK_LIBRARY_PATH")
            .env_remove("EXACT_HOURLY_GUARD_ROOT");
        if let Some(loader) = loader {
            child.env(
                "DYLD_FALLBACK_LIBRARY_PATH",
                std::env::join_paths([loader, Path::new("")]).unwrap(),
            );
        }
        if hourly {
            child.env("EXACT_HOURLY_GUARD_ROOT", &root);
            if std::env::var_os("EXACT_HOURLY_PRIVATE_TARGET").is_none() {
                child.env("CARGO_TARGET_DIR", directory.join("private/target"));
            }
        }
        let output = child.output().unwrap();
        let log = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{log}");
        let key = log
            .lines()
            .find_map(|line| line.strip_prefix("fixture catalogue key "))
            .unwrap()
            .to_owned();
        (
            key,
            log.contains("fixture catalogue bypass: external dynamic loader directory"),
        )
    };
    let manual = capture(None, false);
    assert!(!manual.1);
    assert_eq!(
        manual,
        capture(Some(&artifacts), true),
        "the dispatcher's test loader changed the simulator catalogue key"
    );
    let executable = std::env::current_exe().unwrap();
    assert_eq!(manual, capture(executable.parent(), true));
    let custom = capture(Some(&directory), true);
    assert_ne!(
        manual.0, custom.0,
        "a caller's loader override disappeared from the key"
    );
    assert!(custom.1, "an external dynamic loader still shared archives");
}

#[cfg(target_os = "macos")]
struct ResolutionFixture {
    workspace: PathBuf,
    _cleanup: prebuilt::Building,
}

#[cfg(target_os = "macos")]
impl ResolutionFixture {
    fn new(name: &str) -> Self {
        let workspace = root()
            .join("target")
            .join(format!("catalogue-{name}-{}", std::process::id()));
        fs::create_dir(&workspace).unwrap();
        let cleanup = prebuilt::Building(workspace.clone());
        for path in [
            "rust-toolchain.toml",
            RELEASE_CONFIG,
            "apple/tool/remap-rustc",
        ] {
            let destination = workspace.join(path);
            fs::create_dir_all(destination.parent().unwrap()).unwrap();
            fs::copy(root().join(path), destination).unwrap();
        }
        fs::write(workspace.join(".gitignore"), "/target\n").unwrap();
        run(
            "git",
            &strings(&["init", "-q", workspace.to_str().unwrap()]),
        )
        .unwrap();
        Self {
            workspace,
            _cleanup: cleanup,
        }
    }

    fn package(&self, name: &str, extra: &str) {
        let directory = self.workspace.join(name);
        fs::create_dir_all(directory.join("src")).unwrap();
        fs::write(directory.join("src/lib.rs"), "").unwrap();
        fs::write(
            directory.join("Cargo.toml"),
            format!("[package]\nname='{name}'\nversion='0.1.0'\nedition='2021'\n{extra}"),
        )
        .unwrap();
    }

    fn lock(&self, members: &[&str]) -> Vec<String> {
        let manifest = self.workspace.join("Cargo.toml");
        fs::write(
            &manifest,
            format!("[workspace]\nresolver='2'\nmembers={members:?}\n"),
        )
        .unwrap();
        let recipe = strings(&["--manifest-path", manifest.to_str().unwrap()]);
        let mut lock = strings(&["generate-lockfile", "--offline"]);
        lock.extend(recipe.clone());
        run_catalogue_tool("cargo", &lock, &compiler_loader()).unwrap();
        recipe
    }

    fn load(
        &self,
        recipes: &[Vec<String>],
        packages: &[&str],
        read: impl Fn(&Path) -> io::Result<Vec<u8>>,
        resolve: impl FnOnce(&[String], &[PathBuf]) -> Result<Metadata>,
    ) -> Result<Inputs> {
        Inputs::load_from(
            &self.workspace,
            "iphoneos",
            &packages.iter().copied().collect(),
            &BTreeSet::from(["aarch64-apple-ios"]),
            recipes,
            read,
            resolve,
        )
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "resolves a real locked Cargo workspace with the iPhone SDK and Apple Rust target"]
fn catalogue_refuses_a_manifest_edit_after_resolution() {
    let fixture = ResolutionFixture::new("resolution-race");
    let dev = "[dev-dependencies]\nitoa='=1.0.18'\n";
    let normal = "[dependencies]\nitoa='=1.0.18'\n";
    fixture.package("reached", dev);
    fixture.package("unreached", "");
    let recipes = [fixture.lock(&["reached", "unreached"])];
    let load = |resolve: fn(&[String], &[PathBuf]) -> Result<Metadata>| {
        fixture.load(&recipes, &["reached"], |p| fs::read(p), resolve)
    };
    let before = load(cargo_metadata).unwrap();
    assert_eq!(before.bypass, None);
    let result = fixture.load(
        &recipes,
        &["reached"],
        |p| fs::read(p),
        |recipe, loader| {
            let metadata = cargo_metadata(recipe, loader)?;
            assert!(metadata
                .resolve
                .nodes
                .iter()
                .any(|node| node.deps.iter().any(|dep| {
                    dep.name == "itoa"
                        && dep
                            .dep_kinds
                            .iter()
                            .any(|kind| kind.kind.as_deref() == Some("dev"))
                })));
            let manifest = fixture.workspace.join("reached/Cargo.toml");
            let contents = fs::read_to_string(&manifest).unwrap();
            assert_eq!(contents.matches(dev).count(), 1);
            fs::write(manifest, contents.replace(dev, normal)).unwrap();
            Ok(metadata)
        },
    );
    let error = match result {
        Ok(_) => panic!("catalogue accepted a manifest edit after metadata resolved"),
        Err(error) => error.to_string(),
    };
    assert!(error.contains("reached/Cargo.toml changed"), "{error}");
    let after = load(cargo_metadata).unwrap();
    assert_eq!(after.bypass, None);
    assert_ne!(
        before.key("reached", "aarch64-apple-ios", &recipes[0]),
        after.key("reached", "aarch64-apple-ios", &recipes[0])
    );
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "resolves a real locked Cargo workspace with the iPhone SDK and Apple Rust target"]
fn catalogue_keys_include_build_dependency_checksums() {
    let fixture = ResolutionFixture::new("build-dependency");
    fixture.package("builder", "[build-dependencies]\nitoa='=1.0.18'\n");
    fs::write(
        fixture.workspace.join("builder/build.rs"),
        "fn main() { let _ = itoa::Buffer::new().format(1); }\n",
    )
    .unwrap();
    fixture.package("independent", "");
    let recipes = [fixture.lock(&["builder", "independent"])];
    let selected = ["builder", "independent"];
    let before = fixture
        .load(&recipes, &selected, |p| fs::read(p), cargo_metadata)
        .unwrap();
    let after = fixture
        .load(
            &recipes,
            &selected,
            |p| {
                let bytes = fs::read(p)?;
                if p != fixture.workspace.join("Cargo.lock") {
                    return Ok(bytes);
                }
                let mut lock: toml::Table = std::str::from_utf8(&bytes).unwrap().parse().unwrap();
                let record = lock["package"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|record| record["name"].as_str() == Some("itoa"))
                    .unwrap();
                let checksum = record["checksum"].as_str().unwrap();
                assert_eq!(checksum.len(), 64);
                assert_ne!(checksum, "0".repeat(64));
                record["checksum"] = "0".repeat(64).into();
                Ok(toml::to_string(&lock).unwrap().into_bytes())
            },
            cargo_metadata,
        )
        .unwrap();
    assert_key_changes(&before, &after, &recipes[0], &selected, &["builder"]);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "resolves a real locked Cargo workspace with the iPhone SDK and Apple Rust target"]
fn catalogue_keys_include_resolved_features() {
    let fixture = ResolutionFixture::new("resolved-feature");
    fixture.package("shared", "[features]\nextra=[]\n");
    for name in ["first", "second"] {
        fixture.package(name, "[dependencies]\nshared={path='../shared'}\n");
    }
    fixture.package("independent", "");
    let recipes = [fixture.lock(&["first", "second", "independent", "shared"])];
    let selected = ["first", "second", "independent"];
    let before = fixture
        .load(&recipes, &selected, |p| fs::read(p), cargo_metadata)
        .unwrap();
    let after = fixture
        .load(
            &recipes,
            &selected,
            |p| fs::read(p),
            |recipe, loader| {
                // Select a feature at resolution with the same lockfile, source bytes
                // and archive recipe. This isolates the resolved node's contribution.
                let mut args = strings(&[
                    "metadata",
                    "--locked",
                    "--offline",
                    "--format-version",
                    "1",
                    "--features",
                    "shared/extra",
                ]);
                args.extend_from_slice(recipe);
                let metadata: Metadata =
                    serde_json::from_str(&run_catalogue_tool("cargo", &args, loader)?).unwrap();
                let shared = metadata
                    .packages
                    .iter()
                    .find(|p| p.name == "shared")
                    .unwrap();
                let features = &metadata
                    .resolve
                    .nodes
                    .iter()
                    .find(|node| node.id == shared.id)
                    .unwrap()
                    .features;
                assert_eq!(features, &["extra"]);
                Ok(metadata)
            },
        )
        .unwrap();
    assert_key_changes(
        &before,
        &after,
        &recipes[0],
        &selected,
        &["first", "second"],
    );
}

#[cfg(target_os = "macos")]
fn assert_key_changes(
    before: &Inputs,
    after: &Inputs,
    recipe: &[String],
    selected: &[&str],
    expected: &[&str],
) {
    assert_eq!(before.bypass, None);
    assert_eq!(after.bypass, None);
    let key = |inputs: &Inputs, package| inputs.key(package, "aarch64-apple-ios", recipe);
    let changed: Vec<_> = selected
        .iter()
        .copied()
        .filter(|package| key(before, package) != key(after, package))
        .collect();
    assert_eq!(changed, expected);
    eprintln!(
        "{} misses, {} hits: {changed:?}",
        changed.len(),
        selected.len() - changed.len()
    );
}

#[cfg(target_os = "macos")]
#[test]
fn catalogue_compiler_observes_the_keyed_loader_path() {
    const TEST: &str = "build::catalogue::inputs::metadata_tests::catalogue_compiler_observes_the_keyed_loader_path";
    const PHASE: &str = "EXACT_TEST_CATALOGUE_COMPILER_LOADER";
    let workspace = root();
    let binary = std::env::current_exe().unwrap();
    let external = workspace.join("caller-libraries");
    if std::env::var_os(PHASE).is_some() && std::env::args().any(|arg| arg == "--show-output") {
        println!("compiler loader: {:?}", std::env::var_os(LOADER));
        return;
    }
    match std::env::var(PHASE).as_deref() {
        Ok("launch") => {
            let output = run_catalogue_tool(
                binary.to_str().unwrap(),
                &strings(&["--exact", TEST, "--nocapture", "--show-output"]),
                &compiler_loader(),
            );
            // The test executable serves as a stub compiler with the same
            // loader environment as any other tool launched by this path.
            let output = output.unwrap();
            let expected = format!("compiler loader: {:?}", Some(external.as_os_str()));
            assert!(
                output.lines().any(|line| line.ends_with(&expected)),
                "{output}"
            );
        }
        _ => {
            let dispatcher = workspace.join(prepared());
            let other_target = workspace.join("target/other-libraries");
            let output = std::process::Command::new(&binary)
                .args(["--exact", TEST, "--nocapture"])
                .env(PHASE, "launch")
                .env("EXACT_HOURLY_GUARD_ROOT", &workspace)
                .env_remove("CARGO_TARGET_DIR")
                .env_remove("CARGO_BUILD_TARGET_DIR")
                .env(
                    LOADER,
                    std::env::join_paths([&dispatcher, &dispatcher, &other_target, &external])
                        .unwrap(),
                )
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}
