#[test]
fn exporter_refuses_a_destination_argument() {
    let dir = std::env::temp_dir().join(format!("exact-export-destination-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let manifest = dir.join("app.json");
    std::fs::write(&manifest, "keep manifest").unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_export-declarations"))
        .arg(&dir)
        .output()
        .unwrap();
    let unchanged = std::fs::read_to_string(manifest);
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("registry declarations directory"));
    assert_eq!(unchanged.unwrap(), "keep manifest");
}
