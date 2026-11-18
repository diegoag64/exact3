use exact_apple_tool::{build, Result};

#[test]
#[ignore = "prepares the shared simulator catalogue for hourly readers"]
fn simulator_catalogue() -> Result<()> {
    build::prebuild(true)
}

#[test]
#[ignore = "prepares the shared device catalogue for hourly readers"]
fn device_catalogue() -> Result<()> {
    build::prebuild(false)
}

#[test]
#[ignore = "prepares the shared resident host for hourly readers"]
fn resident_host() -> Result<()> {
    build::prebuild_resident()
}

#[path = "hourly/mod.rs"]
mod hourly;

#[test]
#[cfg(target_os = "macos")]
#[ignore = "checks catalogue admission against real compiler inputs"]
fn declared_reader_refuses_unpublished_compiler_inputs() {
    if std::env::var_os("EXACT_TEST_UNPUBLISHED_CATALOGUE").is_some() {
        let error = hourly::catalogue(true).unwrap_err().to_string();
        assert!(
            error.contains("simulator catalogue") && error.contains("prebuild simulator"),
            "{error}"
        );
        return;
    }
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "declared_reader_refuses_unpublished_compiler_inputs",
        ])
        .env("EXACT_TEST_UNPUBLISHED_CATALOGUE", "1")
        .env("EXACT_HOURLY_PREBUILT", "cache:apple-simulator")
        .env("RUSTFLAGS", "--cfg exact_unpublished_catalogue_seed")
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "{}",
        String::from_utf8_lossy(&child.stdout)
    );
}
