//! Optional image flags and density maps for the runtime-owned projection.
use super::{vk, xr, Image, Result, Size};
use crate::ProjectionOptions;
use ash::vk::Handle;
use std::ptr;
use xr::sys::{self, Handle as _};

#[cfg(any(target_os = "android", test))]
pub(crate) fn configure(
    options: ProjectionOptions,
    available: &xr::ExtensionSet,
    extensions: &mut xr::ExtensionSet,
) -> Result<()> {
    if options.implicit_resolve && !available.meta_vulkan_swapchain_create_info {
        return Err("implicit resolve requires XR_META_vulkan_swapchain_create_info".into());
    }
    if options.fixed_medium {
        enable(available, extensions)?;
    }
    extensions.meta_vulkan_swapchain_create_info = options.implicit_resolve;
    Ok(())
}

#[cfg(any(target_os = "android", test))]
pub(crate) fn enable(
    available: &xr::ExtensionSet,
    extensions: &mut xr::ExtensionSet,
) -> Result<()> {
    if !(available.fb_swapchain_update_state
        && available.fb_foveation
        && available.fb_foveation_configuration
        && available.fb_foveation_vulkan)
    {
        return Err("need OpenXR swapchain updates and configurable Vulkan foveation".into());
    }
    extensions.fb_swapchain_update_state = true;
    extensions.fb_swapchain_update_state_vulkan = available.fb_swapchain_update_state_vulkan;
    extensions.fb_foveation = true;
    extensions.fb_foveation_configuration = true;
    extensions.fb_foveation_vulkan = true;
    Ok(())
}

pub(super) fn create(
    session: &xr::Session<xr::Vulkan>,
    format: vk::Format,
    size: Size,
    options: ProjectionOptions,
) -> Result<(xr::Swapchain<xr::Vulkan>, Vec<Image>)> {
    let instance = session.instance();
    let foveation = sys::SwapchainCreateInfoFoveationFB {
        ty: sys::SwapchainCreateInfoFoveationFB::TYPE,
        next: ptr::null_mut(),
        flags: sys::SwapchainCreateFoveationFlagsFB::FRAGMENT_DENSITY_MAP,
    };
    let next = if options.fixed_medium {
        ptr::from_ref(&foveation).cast()
    } else {
        ptr::null()
    };
    let flags = sys::VulkanSwapchainCreateInfoMETA {
        ty: sys::VulkanSwapchainCreateInfoMETA::TYPE,
        next,
        additional_create_flags: vk::ImageCreateFlags::MULTISAMPLED_RENDER_TO_SINGLE_SAMPLED_EXT
            .as_raw()
            .into(),
        additional_usage_flags: 0,
    };
    let info = sys::SwapchainCreateInfo {
        ty: sys::SwapchainCreateInfo::TYPE,
        next: if options.implicit_resolve {
            ptr::from_ref(&flags).cast()
        } else {
            next
        },
        create_flags: xr::SwapchainCreateFlags::EMPTY,
        usage_flags: xr::SwapchainUsageFlags::COLOR_ATTACHMENT | xr::SwapchainUsageFlags::SAMPLED,
        format: format.as_raw().into(),
        sample_count: 1,
        width: size.width,
        height: size.height,
        face_count: 1,
        array_size: 2,
        mip_count: 1,
    };
    let mut raw = sys::Swapchain::NULL;
    // SAFETY: All extension structures live through their calls. Transfer
    // ownership immediately so a failed update or enumeration drops the chain.
    let chain = unsafe {
        check((instance.fp().create_swapchain)(
            session.as_raw(),
            &info,
            &mut raw,
        ))?;
        xr::Swapchain::from_raw(session.clone(), raw)
    };
    if options.implicit_resolve {
        crate::log(false, "Vulkan implicit resolve swapchain created");
    }
    if !options.fixed_medium {
        let images = chain
            .enumerate_images()?
            .into_iter()
            .map(|raw| Image {
                color: vk::Image::from_raw(raw),
                density: None,
            })
            .collect::<Vec<_>>();
        if images.is_empty() || images.iter().any(|image| image.color == vk::Image::null()) {
            return Err("invalid implicit resolve swapchain".into());
        }
        return Ok((chain, images));
    }
    let update = instance
        .exts()
        .fb_swapchain_update_state
        .as_ref()
        .ok_or("missing swapchain updates")?;
    let profile = session.create_foveation_profile(Some(xr::FoveationLevelProfile {
        level: xr::FoveationLevelFB::MEDIUM,
        vertical_offset: 0.,
        dynamic: xr::FoveationDynamicFB::DISABLED,
    }))?;
    // SAFETY: The profile and swapchain belong to this live session.
    unsafe {
        let state = sys::SwapchainStateFoveationFB {
            ty: sys::SwapchainStateFoveationFB::TYPE,
            next: ptr::null_mut(),
            flags: sys::SwapchainStateFoveationFlagsFB::EMPTY,
            profile: profile.as_raw(),
        };
        check((update.update_swapchain)(raw, ptr::from_ref(&state).cast()))?;
    }
    let enumerate = instance.fp().enumerate_swapchain_images;
    let mut count = 0;
    // SAFETY: The zero-capacity query writes only the count.
    unsafe {
        check(enumerate(raw, 0, &mut count, ptr::null_mut()))?;
    }
    if count == 0 {
        return Err("empty foveated swapchain".into());
    }
    let mut maps = vec![
        sys::SwapchainImageFoveationVulkanFB {
            ty: sys::SwapchainImageFoveationVulkanFB::TYPE,
            next: ptr::null_mut(),
            image: 0,
            width: 0,
            height: 0,
        };
        count as usize
    ];
    let mut colors: Vec<_> = maps
        .iter_mut()
        .map(|map| sys::SwapchainImageVulkanKHR {
            ty: sys::SwapchainImageVulkanKHR::TYPE,
            next: ptr::from_mut(map).cast(),
            image: 0,
        })
        .collect();
    // SAFETY: Each initialized output header points at its own map. Both
    // arrays retain their addresses until the runtime fills the whole set.
    unsafe {
        check(enumerate(
            raw,
            count,
            &mut count,
            colors.as_mut_ptr().cast(),
        ))?;
    }
    if count as usize != colors.len() {
        return Err("foveated image count changed".into());
    }
    let images = colors
        .into_iter()
        .zip(maps)
        .map(|(color, map)| pair(color.image, map))
        .collect::<Result<Vec<_>>>()?;
    let (_, extent) = images[0].density.unwrap();
    crate::log(
        false,
        &format!(
            "Vulkan fixed medium maps {count} at {}x{}",
            extent.width, extent.height
        ),
    );
    Ok((chain, images))
}

fn check(status: sys::Result) -> Result<()> {
    if status == sys::Result::SUCCESS {
        Ok(())
    } else {
        Err(status.into())
    }
}

pub(super) fn pair(color: u64, map: sys::SwapchainImageFoveationVulkanFB) -> Result<Image> {
    if color == 0 || map.image == 0 || color == map.image || map.width == 0 || map.height == 0 {
        return Err("invalid OpenXR color image or density map".into());
    }
    Ok(Image {
        color: vk::Image::from_raw(color),
        density: Some((
            vk::Image::from_raw(map.image),
            Size {
                width: map.width,
                height: map.height,
            },
        )),
    })
}
