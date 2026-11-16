use exact_apple_tool::{
    build::{self, Options},
    root, Result,
};
#[test]
#[ignore = "links release and development simulator byte specimens"]
fn resident_development_bytes() -> Result<()> {
    build::prebuild(true)?;
    build::prebuild_resident()?;
    let release = build::build_app(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        "notes",
    )?;
    let development =
        build::build_resident("bytes", &root().join("target/skelios/resident-bytes"))?;
    let value = serde_json::json!({"release":release,"development":development,
        "added_executable_bytes":development.executable_bytes as i64-release.executable_bytes as i64,
        "added_bundle_bytes":development.bundle_bytes as i64-release.bundle_bytes as i64});
    std::fs::write(
        root().join("target/ioshost-development-bytes.json"),
        serde_json::to_vec_pretty(&value).unwrap(),
    )
    .unwrap();
    eprintln!(
        "development adds {} executable bytes, {} bundle bytes",
        value["added_executable_bytes"], value["added_bundle_bytes"]
    );
    Ok(())
}
