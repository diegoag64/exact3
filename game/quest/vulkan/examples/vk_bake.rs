//! Bake the tracking example offline with the engine's pinned validator.
#[cfg(not(target_os = "android"))]
#[path = "tracking/layout.rs"]
mod layout;
#[cfg(not(target_os = "android"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("provide a manifest output path")?;
    let validator = exact_gpu_bake::SpirvValidator::open(
        std::env::var_os("SPIRV_VAL").unwrap_or_else(|| "spirv-val".into()),
    )?;
    let shader = exact_gpu_bake::bake_vulkan(
        include_str!("tracking/scene.wgsl"),
        &[&layout::vertices()],
        &validator,
    )?;
    std::fs::write(path, exact_gpu_manifest::encode_vulkan_manifest(&[shader])?)?;
    Ok(())
}

#[cfg(target_os = "android")]
fn main() {}
