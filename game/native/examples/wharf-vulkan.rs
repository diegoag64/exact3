//! Wharf on the Vulkan screen with its baked bundle beside the executable.
//! Build with `--no-default-features` for the Vulkan executor alone.

#[cfg(target_os = "linux")]
struct WharfManifest;

#[cfg(target_os = "linux")]
impl exact_game_native::vulkan::Manifest for WharfManifest {
    fn register(device: &mut exact_gpu_vulkan::VulkanDevice, bytes: &[u8]) -> Result<(), String> {
        let pin = include_str!("support/wharf-vulkan.sha256").trim_end();
        // SAFETY: The pin is from Wharf's validated census bake, independent of the file supplied at launch.
        unsafe { device.register_pinned_manifest(bytes, pin) }
    }
}

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    baked::main(
        exact_game_native::run_with::<exact_game_native::vulkan::VulkanWith<WharfManifest>, _>,
        Ok,
    )
}

/// On other systems, name the example that runs there.
#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("the Vulkan screen runs on Linux; fix: run --example wharf");
    std::process::ExitCode::FAILURE
}

#[cfg(target_os = "linux")]
#[path = "support/bundle.rs"]
mod bundle;
#[cfg(target_os = "linux")]
#[path = "support/wharf_keys.rs"]
mod keys;

#[cfg(target_os = "linux")]
#[path = "support/wharf_baked.rs"]
mod baked;
