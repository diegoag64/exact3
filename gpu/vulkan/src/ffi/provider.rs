//! Optional creation hooks for runtimes that mandate a physical device (LLP 1187.003).
use super::{Adapter, Context, Instance};
use crate::{VulkanDevice, presentation_mode::Plain};
use ash::{Entry, vk};
use exact_gpu_device::Capabilities;
use std::rc::Rc;

/// Supplies Vulkan creation calls only. The backend owns both returned objects.
///
/// # Safety
/// Implementations must use the supplied loader and create infos, preserving
/// features, queue requests, callbacks and extension chains. Transfer unique
/// ownership with the default allocator. Retain no pointers into the calls.
/// Returned objects must remain valid independently of the provider.
pub unsafe trait VulkanProvider {
    /// Extra dependencies of instance extensions injected by the runtime.
    fn instance_extensions(&self) -> &[&std::ffi::CStr] {
        &[]
    }

    /// Use fences if the runtime supplies its own timeline feature structure.
    /// This avoids duplicate device-create entries without assuming the
    /// runtime enables timeline semaphores for application use.
    fn requires_fences(&self) -> bool {
        false
    }

    /// Use a dedicated two-view device for every scene pass.
    fn stereo_multiview(&self) -> bool {
        false
    }

    /// Require fragment density maps for direct stereo attachments.
    fn fragment_density_map(&self) -> bool {
        false
    }

    /// Require VK_EXT_multisampled_render_to_single_sampled on this device.
    /// Every direct resolve destination must have been created with the
    /// corresponding Vulkan image flag. Ordinary device-owned passes are unchanged.
    fn implicit_resolve(&self) -> bool {
        false
    }

    /// Choose a version between Vulkan 1.1 and the backend/loader ceiling.
    fn api_version(&self, ceiling: u32) -> Result<u32, String>;

    /// # Safety
    /// The caller supplies a valid creation chain and keeps the loader and
    /// any debug callback data alive for the lifetime of the instance.
    unsafe fn create_instance(
        &self,
        entry: &Entry,
        info: &vk::InstanceCreateInfo<'_>,
    ) -> Result<vk::Instance, String>;

    /// # Safety
    /// The instance must be live and created by this provider.
    unsafe fn physical_device(
        &self,
        instance: &ash::Instance,
    ) -> Result<vk::PhysicalDevice, String>;

    /// # Safety
    /// The adapter belongs to the live instance created with this loader.
    /// The creation chain and its pointers are valid through this call.
    unsafe fn create_device(
        &self,
        entry: &Entry,
        physical: vk::PhysicalDevice,
        info: &vk::DeviceCreateInfo<'_>,
    ) -> Result<vk::Device, String>;
}

/// Borrowed handles for a runtime graphics binding. Valid only until device
/// destruction or loss. The backend retains exclusive ownership of the queue.
pub struct VulkanBinding {
    pub instance: vk::Instance,
    pub physical_device: vk::PhysicalDevice,
    pub device: vk::Device,
    pub queue_family_index: u32,
    pub queue_index: u32,
}

impl VulkanDevice {
    /// Before submitting work, opt into view-independent depth-only passes.
    /// These passes must use a sampled, single-sample Depth32Float target
    /// and a view-independent camera. Color passes keep stereo depth.
    pub fn share_depth_passes(&mut self) -> Result<(), String> {
        if self.cx.view_mask == 0 || self.serial != 0 || !self.objects.is_empty() {
            return Err("shared depth requires an unused multiview queue".into());
        }
        self.cx.shared_depth.set(true);
        Ok(())
    }

    /// Open a dedicated two-view offscreen queue. Attachment sizes are per
    /// view. ReadTexture returns both layers vertically, left above right.
    /// Only direct draws, single-level targets and shared presentation are
    /// supported. Sampled assets stay ordinary textures. A sampled
    /// single-sample depth attachment reads layer zero. Render it with a
    /// view-independent light camera for a shared shadow map.
    pub fn new_multiview(requested: Capabilities, validation: bool) -> Result<Self, String> {
        let mut selected =
            super::VulkanAdapter::configured::<Plain>(validation, true, requested, None)?;
        selected.adapter.enable_stereo(&selected.instance)?;
        selected.open()
    }

    /// Open one offscreen queue on the mandatory adapter. Recreate the binding
    /// together with its runtime session on device loss.
    pub fn with_provider(
        requested: Capabilities,
        validation: bool,
        provider: &dyn VulkanProvider,
    ) -> Result<(Self, VulkanBinding), String> {
        // SAFETY: No saved bytes enter the driver.
        unsafe { Self::with_provider_cache(requested, validation, provider, None) }
    }

    /// Open a provider-selected adapter with an optional saved pipeline cache.
    ///
    /// # Safety
    /// The bytes must meet the private-storage and provenance requirements
    /// of [`Self::with_trusted_pipeline_cache`]. The envelope detects damage,
    /// not replacement by another party.
    pub unsafe fn with_provider_cache(
        requested: Capabilities,
        validation: bool,
        provider: &dyn VulkanProvider,
        saved: Option<&[u8]>,
    ) -> Result<(Self, VulkanBinding), String> {
        let instance = Rc::new(Instance::open(validation, None, Some(provider))?);
        // SAFETY: The provider created this live instance above.
        let physical = unsafe { provider.physical_device(&instance.raw) }?;
        // SAFETY: The instance and loader outlive enumeration and probing.
        let adapters = unsafe { instance.raw.enumerate_physical_devices() }
            .map_err(|e| format!("enumerate Vulkan adapters: {e:?}"))?;
        if !adapters.contains(&physical) {
            return Err("runtime selected an adapter outside this Vulkan instance".into());
        }
        let timeline = !provider.requires_fences();
        let mut adapter = Adapter::probe::<Plain>(&instance, physical, timeline)?;
        if provider.stereo_multiview() {
            adapter.enable_stereo(&instance)?;
        }
        if provider.fragment_density_map() {
            adapter.enable_density_map(&instance)?;
        }
        if provider.implicit_resolve() {
            adapter.enable_implicit_resolve(&instance)?;
        }
        adapter.profile.grant(requested)?;
        let family = adapter.family;
        let opened = saved.map(|bytes| crate::cache::open(bytes, &adapter.properties));
        let native = opened.as_ref().and_then(|o| o.as_ref().ok());
        let (cx, refused) = Context::on_adapter::<Plain>(
            instance,
            adapter,
            requested,
            native.copied().unwrap_or_default(),
            Some(provider),
        )?;
        let binding = VulkanBinding {
            instance: cx.instance.raw.handle(),
            physical_device: physical,
            device: cx.raw.handle(),
            queue_family_index: family,
            queue_index: 0,
        };
        let mut device = Self::from_context(cx, requested, validation, timeline)?;
        device.record_cache(opened, refused);
        Ok((device, binding))
    }
}

pub(super) fn checked_version(provider: &dyn VulkanProvider, ceiling: u32) -> Result<u32, String> {
    let selected = provider.api_version(ceiling)?;
    if !(vk::API_VERSION_1_1..=ceiling).contains(&selected) {
        return Err("runtime Vulkan version outside the supported range".into());
    }
    Ok(selected)
}

#[cfg(test)]
pub(super) mod tests;
