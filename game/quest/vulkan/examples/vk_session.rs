//! Windows session probe. Stage the pinned Khronos DLL as described in README.md.
#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use exact_game_quest_vulkan::Headset;
    use openxr as xr;
    let loader = std::env::current_exe()?.with_file_name("openxr_loader.dll");
    if !loader.is_file() {
        return Err(format!("stage the pinned Khronos loader at {}", loader.display()).into());
    }
    // SAFETY: Load the application-local Khronos library by absolute path.
    let entry = unsafe { xr::Entry::load_from(&loader, &()) }?;
    if !entry.enumerate_extensions()?.khr_vulkan_enable2 {
        return Err("active runtime does not support XR_KHR_vulkan_enable2".into());
    }
    let mut extensions = xr::ExtensionSet::default();
    extensions.khr_vulkan_enable2 = true;
    let instance = entry.create_instance(
        &xr::ApplicationInfo {
            application_name: "Exact Vulkan probe",
            application_version: 1,
            engine_name: "Exact",
            engine_version: 3,
            api_version: xr::Version::new(1, 0, 34),
        },
        &extensions,
        &[],
        &(),
    )?;
    eprintln!("OpenXR runtime: {}", instance.properties()?.runtime_name);
    let system = instance
        .system(xr::FormFactor::HEAD_MOUNTED_DISPLAY)
        .map_err(|e| {
            format!("OpenXR headset unavailable ({e}). Connect it to the active runtime and retry.")
        })?;
    let headset = Headset::open(&instance, system, Default::default(), false)?;
    println!(
        "Vulkan session opened. Swapchain formats: {:?}",
        headset.formats()?
    );
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Use this probe on Windows with an active OpenXR runtime.");
}
