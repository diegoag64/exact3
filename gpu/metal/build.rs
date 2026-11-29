//! Compiles the availability shim on Apple targets, at the executor's
//! admitted minimum system (LLP 1187 D7).
fn main() {
    println!("cargo:rerun-if-changed=shim/availability.c");
    if std::env::var("CARGO_CFG_TARGET_VENDOR").as_deref() != Ok("apple") {
        return;
    }
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap();
    let sim = std::env::var("CARGO_CFG_TARGET_ABI").as_deref() == Ok("sim");
    let minimum = match (os.as_str(), sim) {
        ("macos", _) => "-mmacosx-version-min=13.0",
        ("ios", false) => "-mios-version-min=16.0",
        ("ios", true) => "-mios-simulator-version-min=16.0",
        ("tvos", false) => "-mtvos-version-min=16.0",
        ("tvos", true) => "-mtvos-simulator-version-min=16.0",
        ("visionos", false) => "-mxros-version-min=1.0",
        ("visionos", true) => "-mxros-simulator-version-min=1.0",
        (other, _) => panic!("no admitted minimum for {other}"),
    };
    cc::Build::new()
        .file("shim/availability.c")
        .flag(minimum)
        .compile("exact_gpu_metal_availability");
    println!("cargo:rustc-link-lib=framework=QuartzCore");
}
