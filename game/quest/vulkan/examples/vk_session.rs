//! Windows session probe. Stage the pinned Khronos DLL as described in README.md.
#[cfg(windows)]
mod tracking;

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use exact_game_quest_vulkan::Headset;
    use openxr as xr;
    if std::env::args().any(|a| a == "--offscreen") {
        return tracking::offscreen(std::env::args().any(|a| a == "--multiview"));
    }
    let loader = std::env::current_exe()?.with_file_name("openxr_loader.dll");
    if !loader.is_file() {
        return Err(format!("stage the pinned Khronos loader at {}", loader.display()).into());
    }
    // SAFETY: Load the application-local Khronos library by absolute path.
    let entry = unsafe { xr::Entry::load_from(&loader, &()) }?;
    let available = entry.enumerate_extensions()?;
    if !available.khr_vulkan_enable2 {
        return Err("active runtime does not support XR_KHR_vulkan_enable2".into());
    }
    let mut extensions = xr::ExtensionSet::default();
    extensions.khr_vulkan_enable2 = true;
    extensions.meta_touch_controller_plus = available.meta_touch_controller_plus;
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
    let mode = if std::env::args().any(|a| a == "--multiview") {
        exact_game_quest_vulkan::StereoMode::Multiview
    } else {
        exact_game_quest_vulkan::StereoMode::TwoPass
    };
    let validation = std::env::var("EXACT_XR_VALIDATE").as_deref() == Ok("1");
    let headset = Headset::open_with_mode(&instance, system, Default::default(), validation, mode)?;
    println!(
        "Vulkan session opened. Swapchain formats: {:?}",
        headset.formats()?
    );
    if std::env::args().any(|a| a == "--tracking") {
        return tracking::run(headset);
    }
    if std::env::args().any(|arg| arg == "--stereo") {
        let mut shown = 0;
        headset.run_stereo(|_| {
            if shown == 180 {
                return Ok(None);
            }
            shown += 1;
            Ok(Some([marker(0, shown == 1), marker(1, shown == 1)]))
        })?;
        if shown != 180 {
            return Err(format!("session ended after {shown} of 180 stereo frames").into());
        }
        println!("Submitted 180 stereo frames");
    }
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Use this probe on Windows with an active OpenXR runtime.");
}

#[cfg(windows)]
fn marker(eye: u32, create: bool) -> exact_gpu_device::Frame {
    use exact_gpu_device::*;
    let h = Handle::new(eye, 1);
    let mut commands = Vec::new();
    let mut bytes = Vec::new();
    if create {
        let glyph = if eye == 0 {
            [4, 4, 4, 4, 7]
        } else {
            [6, 5, 6, 5, 5]
        };
        for y in 0..32usize {
            for x in 0..32usize {
                let lit = (14..17).contains(&x)
                    && (13..18).contains(&y)
                    && glyph[y - 13] & (1 << (16 - x)) != 0;
                let c = if lit { 160 } else { 32 };
                bytes.extend([c, c, c, 255]);
            }
        }
        commands.push(Command::CreateTexture(
            h,
            TextureDesc {
                size: Size {
                    width: 32,
                    height: 32,
                },
                format: Format::Rgba8UnormSrgb,
                usage: TextureUsage::COPY_DST | TextureUsage::TEXTURE_BINDING,
                samples: SampleCount::One,
                layers: 0,
            },
        ));
        commands.push(Command::WriteTexture(
            h,
            Rect {
                x: 0,
                y: 0,
                width: 32,
                height: 32,
            },
            ByteRange {
                offset: 0,
                length: 4096,
            },
            128,
            0,
        ));
    }
    commands.push(Command::Present {
        target: PresentTarget::SharedTexture(h),
    });
    Frame { commands, bytes }
}

#[cfg(all(windows, test))]
#[test]
#[ignore = "requires a Vulkan driver"]
fn both_eye_markers_can_be_submitted_and_reused() {
    use exact_gpu_device::{Device, ReplyBody, SubmissionId};
    let mut device = exact_gpu_vulkan::VulkanDevice::new(Default::default()).unwrap();
    assert_ne!(marker(0, true).bytes, marker(1, true).bytes);
    for n in 0..4 {
        let id = SubmissionId(n + 1);
        device.submit(id, &marker((n % 2) as u32, n < 2));
        let replies = device.poll();
        assert!(
            replies
                .iter()
                .any(|r| r.submission == id && matches!(r.body, ReplyBody::Committed)),
            "{replies:?}"
        );
    }
    device.drain_images().unwrap();
}
