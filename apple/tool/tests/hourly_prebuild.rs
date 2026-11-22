use exact_apple_tool::{build, Result};

#[test]
#[ignore = "prepares the shared simulator catalogue for hourly readers"]
fn simulator_catalogue() -> Result<()> {
    check_catalogue(true)
}

#[test]
#[ignore = "prepares the shared device catalogue for hourly readers"]
fn device_catalogue() -> Result<()> {
    check_catalogue(false)
}

fn check_catalogue(simulator: bool) -> Result<()> {
    use std::path::Path;
    fn archives(path: &Path) -> std::io::Result<usize> {
        let mut count = 0;
        for entry in path.read_dir()? {
            let entry = entry?;
            count += if entry.file_type()?.is_dir() {
                archives(&entry.path())?
            } else {
                usize::from(entry.path().extension().is_some_and(|suffix| suffix == "a"))
            };
        }
        Ok(count)
    }
    build::prebuild(simulator)?;
    let archive = build::catalogue_archive(simulator, "rust", "session")?;
    let count = archives(archive.ancestors().nth(4).unwrap()).map_err(|e| e.to_string())?;
    assert_eq!(count, 42, "prebuild must publish one set of Apple archives");
    eprintln!("Apple prebuild: {count} archives (simulator={simulator})");
    Ok(())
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
