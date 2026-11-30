pub fn has_collection_code() -> bool {
    let binary = std::env::current_exe().unwrap();
    let output = std::process::Command::new("nm")
        .arg(binary)
        .output()
        .expect("nm reads the linked test binary");
    assert!(output.status.success(), "{:?}", output.stderr);
    let symbols = String::from_utf8(output.stdout).unwrap();
    assert!(
        symbols.contains("exact_plan9generated"),
        "the binary links the v6 codec"
    );
    symbols.contains("exact_plan10collection")
}
