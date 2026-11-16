use super::*;

fn workspace_failures(name: &str, create: impl Fn(&Path) -> Result<()>) -> Vec<&'static str> {
    let root =
        std::env::temp_dir().join(format!("exact-ios-workspace-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir(&root).unwrap();
    let work = root.join("target/skelios/host-key-pid");
    let mut failures = Vec::new();
    if create(&work).is_err() || !work.is_dir() {
        failures.push("cold workspace creates its parents");
    } else if create(&work).is_ok() {
        failures.push("workspace creation stays exclusive");
    }
    let blocked = root.join("blocked");
    fs::write(&blocked, "occupied parent").unwrap();
    let blocked = blocked.join("host-key-pid");
    let error = create(&blocked).unwrap_err().to_string();
    if !error.contains(&blocked.display().to_string()) || !error.contains("repair") {
        failures.push("workspace refusal names its path and fix");
    }
    fs::remove_dir_all(root).unwrap();
    failures
}

#[test]
fn cold_build_workspace_and_named_refusals() {
    assert_eq!(workspace_failures("cold", workspace), Vec::<&str>::new());
}

#[test]
fn seeded_missing_workspace_parent_is_refused() {
    assert_eq!(
        workspace_failures("seed", |work| fs::create_dir(work)
            .map_err(|e| e.to_string().into())),
        [
            "cold workspace creates its parents",
            "workspace refusal names its path and fix"
        ]
    );
}

#[test]
fn seeded_shared_workspace_is_refused() {
    assert_eq!(
        workspace_failures("shared", |work| {
            if work.is_dir() {
                Ok(())
            } else {
                workspace(work)
            }
        }),
        ["workspace creation stays exclusive"]
    );
}

struct Restoring(PathBuf, Vec<u8>);
impl Drop for Restoring {
    fn drop(&mut self) {
        fs::write(&self.0, &self.1).expect("restore the seeded host input");
    }
}

#[test]
#[ignore = "rebuilds a simulator host after changing an owned Swift input"]
fn prebuilt_input_change_rebuilds_and_corruption_is_refused() {
    let mut stages = Vec::new();
    let initial_started = std::time::Instant::now();
    let first = prepare(|name| {
        stages.push(name.to_owned());
        Ok(())
    })
    .unwrap();
    eprintln!(
        "initial host build: {} ms; stages {stages:?}",
        initial_started.elapsed().as_millis()
    );
    validate(&first, "control").unwrap();
    let mut reused = Vec::new();
    assert_eq!(
        prepare(|name| {
            reused.push(name.to_owned());
            Ok(())
        })
        .unwrap(),
        first
    );
    assert!(reused.is_empty(), "a warm host compiles: {reused:?}");
    let input = root().join("apple/development/Input.swift");
    let saved = Restoring(input.clone(), fs::read(&input).unwrap());
    let mut changed = saved.1.clone();
    changed.extend_from_slice(
        format!("\n// Cache input mutation {}.\n", std::process::id()).as_bytes(),
    );
    fs::write(&input, changed).unwrap();
    let mut rebuilt = Vec::new();
    let started = std::time::Instant::now();
    let next = prepare(|name| {
        rebuilt.push(name.to_owned());
        Ok(())
    })
    .unwrap();
    eprintln!("fresh-key host build: {} ms", started.elapsed().as_millis());
    assert_ne!(first, next, "changed Swift input serves the stale host");
    assert_eq!(
        rebuilt,
        ["compile"],
        "changed inputs must announce their rebuild"
    );
    assert_eq!(
        prepare(|_| panic!("another app rebuilds the same host")).unwrap(),
        next
    );
    drop(saved);
    assert_eq!(
        prepare(|_| panic!("restored inputs lose their cached host")).unwrap(),
        first
    );
    let seed = root().join(format!("target/prebuilt-corruption-{}", std::process::id()));
    fs::create_dir_all(seed.join("Hello.app")).unwrap();
    fs::copy(
        first.join("executable.sha256"),
        seed.join("executable.sha256"),
    )
    .unwrap();
    let mut bytes = fs::read(first.join("Hello.app/Hello")).unwrap();
    bytes[0] ^= 1;
    fs::write(seed.join("Hello.app/Hello"), bytes).unwrap();
    let error = validate(&seed, "seeded").unwrap_err().to_string();
    assert!(
        error.contains("corrupt") && error.contains("rebuild"),
        "{error}"
    );
    eprintln!(
        "changed Swift input rebuilds once; warm key reuses; corrupted executable refused: {error}"
    );
    fs::remove_dir_all(seed).unwrap();
}

#[test]
#[ignore = "reads the actual toolchain and SDK under selector aliases and changed compiler flags"]
fn prebuilt_key_uses_resolved_tools_and_compiler_flags() {
    let actual = key().unwrap();
    if let Ok(expected) = std::env::var("EXACT_PREBUILT_KEY_PROBE") {
        if std::env::var_os("EXACT_PREBUILT_CHANGED_FLAGS").is_some() {
            assert_ne!(
                actual, expected,
                "changed compiler flags serve the previous key"
            );
        } else {
            assert_eq!(
                actual, expected,
                "selector aliases rebuild the same resolved toolchain"
            );
        }
        return;
    }
    let sdk = sdk_tool("xcrun", &strings(&["--sdk", "macosx", "--show-sdk-path"])).unwrap();
    let developer = sdk_tool("xcode-select", &strings(&["-p"])).unwrap();
    let selected = sdk_tool("rustup", &strings(&["show", "active-toolchain"])).unwrap();
    for changed in [false, true] {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child
            .args([
                "--exact",
                "build::prebuilt::tests::prebuilt_key_uses_resolved_tools_and_compiler_flags",
                "--ignored",
            ])
            .env("EXACT_PREBUILT_KEY_PROBE", &actual)
            .env("SDKROOT", &sdk)
            .env("DEVELOPER_DIR", &developer)
            .env(
                "RUSTUP_TOOLCHAIN",
                selected.split_whitespace().next().unwrap(),
            );
        if changed {
            child
                .env("RUSTFLAGS", "--cfg exact_prebuilt_key_seed")
                .env("EXACT_PREBUILT_CHANGED_FLAGS", "1");
        }
        assert!(
            child.status().unwrap().success(),
            "key selector/flag seed escaped acceptance"
        );
    }
}
