#[test]
fn names_unsupported_build_options_before_creating_output() {
    use std::process::Command;

    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path().join("apk");
    for option in [
        "Gradle",
        "AAB",
        "bundletool",
        "R8",
        "ProGuard",
        "Kotlin",
        "--abi",
        "toolchain-pack",
        "--signing-key",
        "install",
        "launch",
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_exact-android-tool"))
            .args(["build", "hello"])
            .arg(&directory)
            .arg(option)
            .output()
            .unwrap();
        assert!(!result.status.success());
        let error = String::from_utf8(result.stderr).unwrap();
        assert!(error.contains(option), "expected {option:?} in {error:?}");
        assert!(!directory.exists());
    }
    let result = Command::new(env!("CARGO_BIN_EXE_exact-android-tool"))
        .current_dir(scratch.path())
        .env("ANDROID_HOME", scratch.path().join("missing-sdk"))
        .args(["build", "hello", "--signing-key"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    let error = String::from_utf8(result.stderr).unwrap();
    assert!(
        error.contains("--signing-key") && error.contains("option"),
        "{error}"
    );
    assert!(!scratch.path().join("--signing-key").exists());
}

#[test]
fn refuses_checkout_output_before_sdk_lookup_or_creation() {
    use std::{os::unix::fs::symlink, path::Path, process::Command};

    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scratch = tempfile::tempdir().unwrap();
    let link = scratch.path().join("checkout-link");
    symlink(workspace.join("android/session"), &link).unwrap();
    for directory in [workspace.join("android/session"), link.join("new-output")] {
        let result = Command::new(env!("CARGO_BIN_EXE_exact-android-tool"))
            .env("ANDROID_HOME", scratch.path().join("missing-sdk"))
            .args(["build", "reference"])
            .arg(directory)
            .output()
            .unwrap();
        assert!(!result.status.success());
        let error = String::from_utf8(result.stderr).unwrap();
        assert!(
            error.contains("checkout") && error.contains("target/"),
            "{error}"
        );
    }
    assert!(!link.join("new-output").exists());
}
