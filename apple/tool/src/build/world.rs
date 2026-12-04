use super::*;
use std::process::Command;

pub(super) fn header() -> &'static str {
    include_str!("../../../world/include/exact_world.h")
}

pub(super) fn swift_source(root: &Path) -> PathBuf {
    root.join("apple/world/swift/WorldView.swift")
}

/// Builds `libexact_apple_world.a` for the requested Apple target triple into an
/// isolated target directory under `out_dir` (never touching shared `target/`).
pub(super) fn build_archive(root: &Path, target: &str, out_dir: &Path) -> Result<PathBuf> {
    let manifest = root.join("apple/world/Cargo.toml");
    let cargo_target = out_dir.join("world-target");
    let status = Command::new("cargo")
        .args([
            "build",
            "--manifest-path",
            &manifest.display().to_string(),
            "--release",
            "--target",
            target,
        ])
        .env("CARGO_TARGET_DIR", &cargo_target)
        .status()
        .map_err(|e| format!("failed to spawn cargo for exact-apple-world: {e}"))?;
    if !status.success() {
        return Err(format!("exact-apple-world build failed for target {target}").into());
    }
    let archive = cargo_target
        .join(target)
        .join("release/libexact_apple_world.a");
    if !archive.is_file() {
        return Err(format!("missing compiled world archive at {}", archive.display()).into());
    }
    Ok(archive)
}
