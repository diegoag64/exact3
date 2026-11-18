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

#[test]
#[cfg(target_os = "macos")]
#[ignore = "hashes the real toolchain, SDK and resolved package inputs"]
fn patched_layout_source_changes_the_host_key() {
    let control = key().unwrap();
    let changed = key_with(|path| {
        let mut bytes = fs::read(path)?;
        if path.ends_with("vendor/taffy/src/lib.rs") {
            bytes.extend_from_slice(b"\n// patched dependency seed\n");
        }
        Ok(bytes)
    })
    .unwrap();
    assert_ne!(
        control, changed,
        "vendored layout source is missing from the resident host key"
    );
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "traces the real SDK Swift compiler with separate row module caches"]
fn swift_tool_calls_use_the_rows_module_cache() {
    use std::{os::unix::fs::PermissionsExt, process::Command};

    if std::env::var_os("EXACT_TEST_SWIFT_CACHE_CHILD").is_some() {
        key().unwrap();
        return;
    }
    let out = root()
        .join("target")
        .join(format!("swift-cache-test-{}", std::process::id()));
    fs::create_dir_all(&out).unwrap();
    let _cleanup = Building(out.clone());
    let xcrun = out.join("xcrun");
    fs::write(
        &xcrun,
        r#"#!/bin/sh
if [ "$3" = swiftc ]; then
 if [ -n "$EXACT_TEST_DROP_SWIFT_CACHE" ]; then
  set -- --sdk iphonesimulator swiftc --version
 fi
 printf '%s\n' "$@" > "$EXACT_TEST_SWIFT_TRACE"
fi
exec /usr/bin/xcrun "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&xcrun, fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::join_paths(
        std::iter::once(out.clone())
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    for (name, seed) in [("row-a", false), ("row-b", false), ("seed", true)] {
        let cache = out.join(name);
        let trace = cache.with_extension("args");
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "build::prebuilt::tests::swift_tool_calls_use_the_rows_module_cache",
            ])
            .env("EXACT_TEST_SWIFT_CACHE_CHILD", "1")
            .env("EXACT_TEST_SWIFT_TRACE", &trace)
            .env("EXACT_TEST_DROP_SWIFT_CACHE", if seed { "1" } else { "" })
            .env("EXACT_HOURLY_SWIFT_CACHE", &cache)
            .env("PATH", &path)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        let args = fs::read_to_string(&trace).unwrap();
        let args: Vec<_> = args.lines().collect();
        let expected = ["-module-cache-path", cache.to_str().unwrap()];
        assert_eq!(
            args.windows(2)
                .filter(|pair| pair[0] == "-module-cache-path")
                .collect::<Vec<_>>(),
            if seed {
                vec![]
            } else {
                vec![expected.as_slice()]
            },
            "{name}: SDK compiler invocations must receive only the row's module cache"
        );
    }
}
