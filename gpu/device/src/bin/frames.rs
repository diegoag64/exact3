//! Hostless JavaScript descriptor and exhaustive corpus generation.
fn main() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ring");
    std::fs::write(
        root.join("frame-schema.mjs"),
        exact_gpu_device::frame_schema(),
    )
    .unwrap();
    std::fs::write(
        root.join("reply-schema.mjs"),
        exact_gpu_device::reply_schema(),
    )
    .unwrap();
    std::fs::write(
        root.join("tests/frame-cases.hex"),
        exact_gpu_device::frame_corpus(),
    )
    .unwrap();
    assert!(
        std::process::Command::new("bun")
            .arg(root.join("../device/generate-reader.mjs"))
            .status()
            .unwrap()
            .success()
    );
}
