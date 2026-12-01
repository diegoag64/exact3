//! Ask the native development programs which source files supplied their tests.
use std::path::Path;
use std::process::Command;

pub fn check() {
    let package = Path::new(env!("CARGO_MANIFEST_DIR"));
    let result = Command::new("bun")
        .arg(package.join("../render-core/tests/suite/registered.mjs"))
        .arg(std::env::current_exe().unwrap())
        .current_dir(package)
        .output()
        .expect("run the registration check with the workspace's Bun");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}
