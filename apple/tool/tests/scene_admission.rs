//! Reads the two publications on a device held by the ordinary iOS session pool.
#[allow(dead_code)]
#[path = "../../../session/ios/src"]
mod leased {
    mod pool;
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/scene_admission/cases.rs"
    ));
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/scene_admission/safe_area.rs"
    ));
}
