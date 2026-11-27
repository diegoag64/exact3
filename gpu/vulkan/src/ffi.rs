//! Vulkan calls. All handles belong to one graphics queue and its owning thread.
#![allow(unsafe_code)]

use ash::{Entry, ext, khr, vk};
use gpu_allocator::{
    AllocationSizes, MemoryLocation,
    vulkan::{Allocation, AllocationCreateDesc, AllocationScheme, Allocator, AllocatorCreateDesc},
};
use std::{
    cell::RefCell,
    ffi::CStr,
    rc::Rc,
    sync::{Arc, Mutex},
};

pub(super) type Result<T> = std::result::Result<T, vk::Result>;
pub(super) type Diagnostics = Mutex<Vec<String>>;

struct Instance {
    raw: ash::Instance,
    messenger: vk::DebugUtilsMessengerEXT,
    debug: Option<ext::debug_utils::Instance>,
    diagnostics: Arc<Diagnostics>,
    _entry: Entry,
}

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: All devices have been dropped. The callback data outlives the messenger.
        unsafe {
            if let Some(debug) = &self.debug {
                debug.destroy_debug_utils_messenger(self.messenger, None);
            }
            self.raw.destroy_instance(None);
        }
    }
}

unsafe extern "system" fn diagnostic(
    severity: vk::DebugUtilsMessageSeverityFlagsEXT,
    _: vk::DebugUtilsMessageTypeFlagsEXT,
    info: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    data: *mut std::ffi::c_void,
) -> vk::Bool32 {
    // SAFETY: Vulkan supplies a live message and Instance retains the callback log.
    let (log, message) = unsafe {
        (
            &*data.cast::<Diagnostics>(),
            CStr::from_ptr((*info).p_message),
        )
    };
    if let Ok(mut log) = log.lock() {
        log.push(format!("{severity:?}: {}", message.to_string_lossy()));
    }
    vk::FALSE
}

impl Instance {
    fn open(validation: bool) -> std::result::Result<Self, String> {
        // SAFETY: Load the platform Vulkan loader. Instance retains it for its whole lifetime.
        let entry = unsafe { Entry::load() }.map_err(|e| format!("Vulkan loader: {e}"))?;
        let diagnostics = Arc::new(Diagnostics::default());
        let layers = [c"VK_LAYER_KHRONOS_validation".as_ptr()];
        let extensions = [ext::debug_utils::NAME.as_ptr()];
        // Core checks are on by default; synchronization and best-practice checks are added.
        let on = vk::TRUE;
        let setting = |name| {
            let mut setting = vk::LayerSettingEXT::default()
                .layer_name(c"VK_LAYER_KHRONOS_validation")
                .setting_name(name)
                .ty(vk::LayerSettingTypeEXT::BOOL32);
            setting.value_count = 1;
            setting.p_values = (&raw const on).cast();
            setting
        };
        let enabled = [
            setting(c"validate_sync"),
            setting(c"validate_best_practices"),
        ];
        let mut settings = vk::LayerSettingsCreateInfoEXT::default().settings(&enabled);
        let messenger = vk::DebugUtilsMessengerCreateInfoEXT::default()
            .message_severity(
                vk::DebugUtilsMessageSeverityFlagsEXT::WARNING
                    | vk::DebugUtilsMessageSeverityFlagsEXT::ERROR,
            )
            .message_type(
                vk::DebugUtilsMessageTypeFlagsEXT::GENERAL
                    | vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION
                    | vk::DebugUtilsMessageTypeFlagsEXT::PERFORMANCE,
            )
            .pfn_user_callback(Some(diagnostic))
            .user_data(Arc::as_ptr(&diagnostics).cast_mut().cast());
        let mut creation_messenger = messenger;
        let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_3);
        let mut info = vk::InstanceCreateInfo::default().application_info(&app);
        if validation {
            info = info
                .enabled_layer_names(&layers)
                .enabled_extension_names(&extensions)
                .push_next(&mut settings)
                .push_next(&mut creation_messenger);
        }
        // SAFETY: Info, names and callback data stay live through creation and instance destruction.
        let raw = unsafe { entry.create_instance(&info, None) }
            .map_err(|e| format!("create Vulkan instance: {e:?}; fix: provide a Vulkan 1.3 loader and any requested layer"))?;
        // Enabling the messenger that collects these diagnostics is itself reported once.
        diagnostics.lock().unwrap().retain(|m| {
            !m.contains("BestPractices-vkCreateInstance-specialuse-extension-debugging")
        });
        let mut instance = Self {
            raw,
            messenger: vk::DebugUtilsMessengerEXT::null(),
            debug: None,
            diagnostics,
            _entry: entry,
        };
        if validation {
            let debug = ext::debug_utils::Instance::new(&instance._entry, &instance.raw);
            // SAFETY: The enabled extension, name pointers and retained callback log belong to the instance.
            instance.messenger = unsafe { debug.create_debug_utils_messenger(&messenger, None) }
                .map_err(|e| format!("create Vulkan diagnostics: {e:?}"))?;
            instance.debug = Some(debug);
        }
        Ok(instance)
    }
}

struct Adapter {
    physical: vk::PhysicalDevice,
    family: u32,
    properties: vk::PhysicalDeviceProperties,
    features: vk::PhysicalDeviceFeatures,
    timeline: bool,
    sized_indices: bool,
    robust_indices: bool,
    max_buffer_size: u64,
    #[cfg_attr(not(all(test, feature = "corpus")), allow(dead_code))]
    driver: vk::PhysicalDeviceDriverProperties<'static>,
}

struct MemoryPools {
    device: Allocator,
    staging: Allocator,
}

impl MemoryPools {
    fn pool(&mut self, staging: bool) -> &mut Allocator {
        if staging {
            &mut self.staging
        } else {
            &mut self.device
        }
    }
}

pub(super) struct Context {
    raw: ash::Device,
    instance: Instance,
    physical: vk::PhysicalDevice,
    queue: vk::Queue,
    pool: vk::CommandPool,
    cache: vk::PipelineCache,
    semaphore: vk::Semaphore,
    fences: [vk::Fence; 3],
    memory: RefCell<Option<MemoryPools>>,
    sized_indices: Option<khr::maintenance5::Device>,
    pub robust_indices: bool,
    pub properties: vk::PhysicalDeviceProperties,
    pub max_buffer_size: u64,
    #[cfg(all(test, feature = "corpus"))]
    pub driver: vk::PhysicalDeviceDriverProperties<'static>,
    pub indirect_first_instance: bool,
    pub independent_blend: bool,
    #[cfg(test)]
    pub trace: RefCell<crate::trace::Trace>,
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: The executor drained its one queue, and every resource holding Context is gone.
        unsafe {
            self.raw.destroy_semaphore(self.semaphore, None);
            for fence in self.fences {
                self.raw.destroy_fence(fence, None);
            }
            self.raw.destroy_pipeline_cache(self.cache, None);
            self.raw.destroy_command_pool(self.pool, None);
            self.memory.get_mut().take();
            self.raw.destroy_device(None);
        }
    }
}

impl Context {
    pub fn open(validation: bool, use_timeline: bool) -> std::result::Result<Rc<Self>, String> {
        let instance = Instance::open(validation)?;
        let driver = &instance.raw;
        // SAFETY: Instance and its dispatch table are live during adapter queries.
        let physicals = unsafe { driver.enumerate_physical_devices() }
            .map_err(|e| format!("enumerate Vulkan adapters: {e:?}"))?;
        let candidates = physicals.into_iter().filter_map(|physical| {
            // SAFETY: The physical device came from this instance. Query chains are stack-owned.
            unsafe {
                let properties = driver.get_physical_device_properties(physical);
                if properties.api_version < vk::API_VERSION_1_3 {
                    return None;
                }
                let family = driver
                    .get_physical_device_queue_family_properties(physical)
                    .iter()
                    .position(|q| {
                        q.queue_count > 0 && q.queue_flags.contains(vk::QueueFlags::GRAPHICS)
                    })? as u32;
                let extensions = driver
                    .enumerate_device_extension_properties(physical)
                    .ok()?;
                let has = |name: &CStr| {
                    extensions
                        .iter()
                        .any(|e| CStr::from_ptr(e.extension_name.as_ptr()) == name)
                };
                let mut timeline = vk::PhysicalDeviceTimelineSemaphoreFeatures::default();
                let mut rendering = vk::PhysicalDeviceDynamicRenderingFeatures::default();
                let mut sync = vk::PhysicalDeviceSynchronization2Features::default();
                let mut maintenance5 = vk::PhysicalDeviceMaintenance5FeaturesKHR::default();
                let mut robustness2 = vk::PhysicalDeviceRobustness2FeaturesEXT::default();
                let mut features = vk::PhysicalDeviceFeatures2::default()
                    .push_next(&mut timeline)
                    .push_next(&mut rendering)
                    .push_next(&mut sync);
                if has(khr::maintenance5::NAME) {
                    features = features.push_next(&mut maintenance5);
                }
                if has(ext::robustness2::NAME) {
                    features = features.push_next(&mut robustness2);
                }
                driver.get_physical_device_features2(physical, &mut features);
                let features = features.features;
                if rendering.dynamic_rendering == 0
                    || sync.synchronization2 == 0
                    || features.robust_buffer_access == 0
                {
                    return None;
                }
                let mut maintenance4 = vk::PhysicalDeviceMaintenance4Properties::default();
                let mut about = vk::PhysicalDeviceDriverProperties::default();
                let chain = vk::PhysicalDeviceProperties2::default().push_next(&mut maintenance4);
                driver.get_physical_device_properties2(physical, &mut chain.push_next(&mut about));
                Some(Adapter {
                    physical,
                    family,
                    properties,
                    features,
                    timeline: use_timeline && timeline.timeline_semaphore != 0,
                    sized_indices: maintenance5.maintenance5 != 0,
                    robust_indices: robustness2.robust_buffer_access2 != 0,
                    max_buffer_size: maintenance4.max_buffer_size,
                    driver: vk::PhysicalDeviceDriverProperties {
                        p_next: std::ptr::null_mut(),
                        ..about
                    },
                })
            }
        });
        let priority = |a: &Adapter| match a.properties.device_type {
            vk::PhysicalDeviceType::DISCRETE_GPU => 0,
            vk::PhysicalDeviceType::INTEGRATED_GPU => 1,
            vk::PhysicalDeviceType::VIRTUAL_GPU => 2,
            vk::PhysicalDeviceType::CPU => 3,
            _ => 4,
        };
        let adapter = candidates.min_by_key(priority).ok_or(
            "no Vulkan 1.3 graphics adapter with dynamic rendering, synchronization2 and robustBufferAccess; fix: provide a compatible driver",
        )?;
        Self::create(instance, adapter).map(Rc::new)
    }

    fn create(instance: Instance, a: Adapter) -> std::result::Result<Self, String> {
        let priorities = [1.0];
        let queues = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(a.family)
            .queue_priorities(&priorities)];
        let mut rendering =
            vk::PhysicalDeviceDynamicRenderingFeatures::default().dynamic_rendering(true);
        let mut sync = vk::PhysicalDeviceSynchronization2Features::default().synchronization2(true);
        let mut timeline =
            vk::PhysicalDeviceTimelineSemaphoreFeatures::default().timeline_semaphore(a.timeline);
        let mut maintenance5 =
            vk::PhysicalDeviceMaintenance5FeaturesKHR::default().maintenance5(true);
        let mut robustness2 =
            vk::PhysicalDeviceRobustness2FeaturesEXT::default().robust_buffer_access2(true);
        let mut extensions = Vec::new();
        if a.sized_indices {
            extensions.push(khr::maintenance5::NAME.as_ptr());
        }
        if a.robust_indices {
            extensions.push(ext::robustness2::NAME.as_ptr());
        }
        let features = vk::PhysicalDeviceFeatures::default()
            .robust_buffer_access(true)
            .independent_blend(a.features.independent_blend != 0)
            .draw_indirect_first_instance(a.features.draw_indirect_first_instance != 0);
        let mut info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queues)
            .enabled_extension_names(&extensions)
            .enabled_features(&features)
            .push_next(&mut rendering)
            .push_next(&mut sync)
            .push_next(&mut timeline);
        if a.sized_indices {
            info = info.push_next(&mut maintenance5);
        }
        if a.robust_indices {
            info = info.push_next(&mut robustness2);
        }
        // SAFETY: All requested features and the queue were reported by this physical device.
        let (raw, queue) = unsafe {
            let raw = instance
                .raw
                .create_device(a.physical, &info, None)
                .map_err(|e| format!("create Vulkan device: {e:?}"))?;
            let queue = raw.get_device_queue(a.family, 0);
            (raw, queue)
        };
        let sized_indices = a
            .sized_indices
            .then(|| khr::maintenance5::Device::new(&instance.raw, &raw));
        let mut device = Self {
            raw,
            instance,
            queue,
            sized_indices,
            physical: a.physical,
            robust_indices: a.robust_indices && a.sized_indices,
            properties: a.properties,
            max_buffer_size: a.max_buffer_size,
            #[cfg(all(test, feature = "corpus"))]
            driver: a.driver,
            indirect_first_instance: a.features.draw_indirect_first_instance != 0,
            independent_blend: a.features.independent_blend != 0,
            #[cfg(test)]
            trace: Default::default(),
            pool: vk::CommandPool::null(),
            cache: vk::PipelineCache::null(),
            semaphore: vk::Semaphore::null(),
            fences: [vk::Fence::null(); 3],
            memory: RefCell::new(None),
        };
        device
            .prepare(a.family, a.timeline)
            .map_err(|e| format!("initialize Vulkan queue: {e:?}"))?;
        let allocator = || {
            Allocator::new(&AllocatorCreateDesc {
                instance: device.instance.raw.clone(),
                device: device.raw.clone(),
                physical_device: a.physical,
                debug_settings: Default::default(),
                buffer_device_address: false,
                allocation_sizes: AllocationSizes::new(16 << 20, 4 << 20),
            })
            .map_err(|e| format!("initialize Vulkan memory: {e}"))
        };
        // Staging and local resources use disjoint memory blocks, including on unified devices.
        *device.memory.get_mut() = Some(MemoryPools {
            device: allocator()?,
            staging: allocator()?,
        });
        Ok(device)
    }

    fn prepare(&mut self, family: u32, timeline: bool) -> Result<()> {
        // SAFETY: This queue family owns all command buffers and the initial queue has no work.
        unsafe {
            self.pool = self.raw.create_command_pool(
                &vk::CommandPoolCreateInfo::default().queue_family_index(family),
                None,
            )?;
            self.cache = self
                .raw
                .create_pipeline_cache(&vk::PipelineCacheCreateInfo::default(), None)?;
            if timeline {
                let mut ty = vk::SemaphoreTypeCreateInfo::default()
                    .semaphore_type(vk::SemaphoreType::TIMELINE);
                self.semaphore = self.raw.create_semaphore(
                    &vk::SemaphoreCreateInfo::default().push_next(&mut ty),
                    None,
                )?;
            } else {
                for fence in &mut self.fences {
                    *fence = self
                        .raw
                        .create_fence(&vk::FenceCreateInfo::default(), None)?;
                }
            }
        }
        Ok(())
    }

    #[cfg(all(test, feature = "corpus"))]
    pub fn diagnostic_log(&self) -> Arc<Diagnostics> {
        self.instance.diagnostics.clone()
    }

    pub fn take_diagnostics(&self) -> Vec<String> {
        std::mem::take(&mut *self.instance.diagnostics.lock().unwrap())
    }

    pub fn format_features(&self, format: vk::Format) -> vk::FormatFeatureFlags {
        // SAFETY: The physical device belongs to this instance.
        unsafe {
            self.instance
                .raw
                .get_physical_device_format_properties(self.physical, format)
        }
        .optimal_tiling_features
    }

    pub fn image_limits(
        &self,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
    ) -> Result<vk::ImageFormatProperties> {
        // SAFETY: The physical device and format belong to this instance and match create_image.
        unsafe {
            self.instance
                .raw
                .get_physical_device_image_format_properties(
                    self.physical,
                    format,
                    vk::ImageType::TYPE_2D,
                    vk::ImageTiling::OPTIMAL,
                    usage,
                    vk::ImageCreateFlags::empty(),
                )
        }
    }

    pub fn begin(self: &Rc<Self>) -> Result<Encoder> {
        self.inject(Point::Begin)?;
        let info = vk::CommandBufferAllocateInfo::default()
            .command_pool(self.pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        // SAFETY: The executor owns this command pool exclusively. The returned command buffer is new.
        unsafe {
            let cmd = self.raw.allocate_command_buffers(&info)?[0];
            self.count(true);
            let encoder = Encoder {
                cmd,
                cx: self.clone(),
            };
            self.raw.begin_command_buffer(
                cmd,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )?;
            Ok(encoder)
        }
    }

    pub fn end(&self, encoder: &Encoder) -> Result<()> {
        // SAFETY: The encoder is recording outside rendering on this device.
        unsafe { self.raw.end_command_buffer(encoder.cmd) }
    }

    /// Submits the ended encoder. `ERROR_DEVICE_LOST` leaves its work possibly queued; any
    /// other error leaves it unsubmitted.
    pub fn submit(&self, encoder: &Encoder, serial: u64) -> Result<()> {
        let command = [encoder.cmd];
        let slot = self.fences[serial as usize % self.fences.len()];
        // SAFETY: The encoder belongs to this queue and only a retired fence slot is reset.
        let submitted = unsafe {
            let info = vk::SubmitInfo::default().command_buffers(&command);
            if self.semaphore == vk::Semaphore::null() {
                self.raw.reset_fences(&[slot])?;
                self.raw.queue_submit(self.queue, &[info], slot)
            } else {
                let semaphores = [self.semaphore];
                let values = [serial];
                let mut timeline =
                    vk::TimelineSemaphoreSubmitInfo::default().signal_semaphore_values(&values);
                self.raw.queue_submit(
                    self.queue,
                    &[info.signal_semaphores(&semaphores).push_next(&mut timeline)],
                    vk::Fence::null(),
                )
            }
        };
        submitted.and_then(|()| self.inject(Point::Submit))
    }

    pub fn completed(&self, serial: u64) -> Result<bool> {
        self.inject(Point::Completed)?;
        #[cfg(test)]
        if self.trace.borrow_mut().pending(serial, None) {
            return Ok(false);
        }
        // SAFETY: Only submitted serials are queried, before their fence slot is reused.
        unsafe {
            if self.semaphore == vk::Semaphore::null() {
                self.raw
                    .get_fence_status(self.fences[serial as usize % self.fences.len()])
            } else {
                // A zero-timeout wait reads the same value and is host synchronization the
                // validation layer recognizes, unlike a counter read.
                let info = vk::SemaphoreWaitInfo::default()
                    .semaphores(std::slice::from_ref(&self.semaphore))
                    .values(std::slice::from_ref(&serial));
                match self.raw.wait_semaphores(&info, 0) {
                    Ok(()) => Ok(true),
                    Err(vk::Result::TIMEOUT) => Ok(false),
                    Err(e) => Err(e),
                }
            }
        }
    }

    pub fn wait(&self, serial: u64, timeout: u64) -> Result<()> {
        self.inject(Point::Wait)?;
        #[cfg(test)]
        if self.trace.borrow_mut().pending(serial, Some(timeout)) {
            return Err(vk::Result::TIMEOUT);
        }
        // SAFETY: The serial is in flight on the queue, and completion is awaited on its own object.
        unsafe {
            if self.semaphore == vk::Semaphore::null() {
                self.raw.wait_for_fences(
                    &[self.fences[serial as usize % self.fences.len()]],
                    true,
                    timeout,
                )
            } else {
                let info = vk::SemaphoreWaitInfo::default()
                    .semaphores(std::slice::from_ref(&self.semaphore))
                    .values(std::slice::from_ref(&serial));
                self.raw.wait_semaphores(&info, timeout)
            }
        }
    }

    pub fn idle(&self) -> Result<()> {
        self.inject(Point::Idle)?;
        // SAFETY: The executor owns this queue exclusively.
        unsafe { self.raw.queue_wait_idle(self.queue) }
    }

    fn allocate(
        self: &Rc<Self>,
        requirements: vk::MemoryRequirements,
        location: MemoryLocation,
        linear: bool,
        scheme: AllocationScheme,
    ) -> std::result::Result<Memory, Error> {
        self.inject(Point::Allocate)?;
        let staging = matches!(location, MemoryLocation::CpuToGpu);
        let allocation = self
            .memory
            .borrow_mut()
            .as_mut()
            .unwrap()
            .pool(staging)
            .allocate(&AllocationCreateDesc {
                name: "GPU resource",
                requirements,
                location,
                linear,
                allocation_scheme: scheme,
            })
            .map_err(|e| {
                format!("Vulkan memory allocation: {e}; fix: reduce resource size or count")
            })?;
        self.count(true);
        Ok(Memory {
            allocation: Some(allocation),
            cx: self.clone(),
            staging,
        })
    }

    pub fn buffer(
        self: &Rc<Self>,
        size: u64,
        usage: vk::BufferUsageFlags,
        host: bool,
    ) -> std::result::Result<Buffer, Error> {
        let info = vk::BufferCreateInfo::default()
            .size(size)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        // SAFETY: Checked descriptor and supported usage. The handle is owned before any further work.
        let (handle, needs, dedicated) = unsafe {
            let handle = Owned::new(self.raw.create_buffer(&info, None)?, self);
            let mut dedicated = vk::MemoryDedicatedRequirements::default();
            let mut needs = vk::MemoryRequirements2::default().push_next(&mut dedicated);
            self.raw.get_buffer_memory_requirements2(
                &vk::BufferMemoryRequirementsInfo2::default().buffer(handle.raw),
                &mut needs,
            );
            (
                handle,
                needs.memory_requirements,
                dedicated.requires_dedicated_allocation != 0,
            )
        };
        let location = if host {
            MemoryLocation::CpuToGpu
        } else {
            MemoryLocation::GpuOnly
        };
        let scheme = if dedicated {
            AllocationScheme::DedicatedBuffer(handle.raw)
        } else {
            AllocationScheme::GpuAllocatorManaged
        };
        let memory = self.allocate(needs, location, true, scheme)?;
        let allocation = memory.allocation.as_ref().unwrap();
        if host
            && !allocation
                .memory_properties()
                .contains(vk::MemoryPropertyFlags::HOST_COHERENT)
        {
            return Err(Error::Refused(
                "Vulkan staging needs coherent host-visible memory".into(),
            ));
        }
        // SAFETY: The allocation uses this buffer's requirements and remains owned until its destruction.
        unsafe {
            self.raw
                .bind_buffer_memory(handle.raw, allocation.memory(), allocation.offset())
        }?;
        Ok(Buffer {
            handle,
            memory,
            size,
        })
    }

    pub fn image(
        self: &Rc<Self>,
        info: &vk::ImageCreateInfo<'_>,
    ) -> std::result::Result<Image, Error> {
        // SAFETY: The image descriptor was checked against the physical device.
        let (handle, needs, dedicated) = unsafe {
            let handle = Owned::new(self.raw.create_image(info, None)?, self);
            let mut dedicated = vk::MemoryDedicatedRequirements::default();
            let mut needs = vk::MemoryRequirements2::default().push_next(&mut dedicated);
            self.raw.get_image_memory_requirements2(
                &vk::ImageMemoryRequirementsInfo2::default().image(handle.raw),
                &mut needs,
            );
            (
                handle,
                needs.memory_requirements,
                dedicated.requires_dedicated_allocation != 0,
            )
        };
        let scheme = if dedicated {
            AllocationScheme::DedicatedImage(handle.raw)
        } else {
            AllocationScheme::GpuAllocatorManaged
        };
        let memory = self.allocate(needs, MemoryLocation::GpuOnly, false, scheme)?;
        let allocation = memory.allocation.as_ref().unwrap();
        // SAFETY: This allocation was made for the image requirements and outlives the image handle.
        unsafe {
            self.raw
                .bind_image_memory(handle.raw, allocation.memory(), allocation.offset())
        }?;
        Ok(Image {
            handle,
            _memory: memory,
        })
    }
}

impl crate::VulkanDevice {
    /// Registers baked shaders, all of the call's records or none.
    ///
    /// # Safety
    ///
    /// Each record's words passed the pinned SPIR-V validator: they are this build's bake
    /// output or a manifest that bake wrote. Here a record is checked for corruption, for the
    /// shape of its module and its entry points, and for device limits, not for the rest of
    /// the validator's rules, which `vkCreateShaderModule` requires.
    pub unsafe fn register_shaders(
        &mut self,
        artifacts: Vec<exact_gpu_manifest::vulkan::BakedVulkanShader>,
    ) -> std::result::Result<(), String> {
        self.register(artifacts)
    }
}

pub(super) fn failure(e: vk::Result) -> String {
    format!("Vulkan operation failed: {e:?}; fix: check device limits and availability")
}

/// A failed Vulkan call, or a refusal made before one. Device loss stays typed so every path
/// that meets it reaches the executor's one loss handler.
#[derive(Debug)]
pub(super) enum Error {
    Vulkan(vk::Result),
    Refused(String),
}

impl Error {
    pub fn lost(&self) -> bool {
        matches!(self, Self::Vulkan(vk::Result::ERROR_DEVICE_LOST))
    }

    pub fn reason(self) -> String {
        match self {
            Self::Vulkan(e) => failure(e),
            Self::Refused(reason) => reason,
        }
    }
}

impl From<vk::Result> for Error {
    fn from(e: vk::Result) -> Self {
        Self::Vulkan(e)
    }
}

impl From<String> for Error {
    fn from(reason: String) -> Self {
        Self::Refused(reason)
    }
}

/// Calls at which a test can make the next call fail as the driver would.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Point {
    Allocate,
    Begin,
    /// After the work reached the queue.
    Submit,
    Completed,
    Wait,
    Idle,
}

impl Context {
    fn inject(&self, _point: Point) -> Result<()> {
        #[cfg(test)]
        if let Some(e) = self.trace.borrow_mut().fire(_point) {
            return Err(e);
        }
        Ok(())
    }

    fn count(&self, _created: bool) {
        #[cfg(test)]
        self.trace.borrow_mut().count(_created);
    }
}

pub(super) trait Destroy: Copy {
    fn destroy(self, d: &ash::Device);
}

macro_rules! owned {
    ($($ty:ident : $destroy:ident),+ $(,)?) => {$(
        impl Destroy for vk::$ty {
            fn destroy(self, d: &ash::Device) {
                // SAFETY: Owned keeps the allocating device alive and is dropped after pending use.
                unsafe { d.$destroy(self, None) };
            }
        }
    )+};
}
owned! {
    Buffer: destroy_buffer,
    Image: destroy_image,
    ImageView: destroy_image_view,
    Sampler: destroy_sampler,
    DescriptorSetLayout: destroy_descriptor_set_layout,
    DescriptorPool: destroy_descriptor_pool,
    PipelineLayout: destroy_pipeline_layout,
    ShaderModule: destroy_shader_module,
    Pipeline: destroy_pipeline,
}

pub(super) struct Owned<T: Destroy> {
    pub raw: T,
    cx: Rc<Context>,
}

impl<T: Destroy> Owned<T> {
    fn new(raw: T, cx: &Rc<Context>) -> Self {
        cx.count(true);
        Self {
            raw,
            cx: cx.clone(),
        }
    }
}

impl<T: Destroy> Drop for Owned<T> {
    fn drop(&mut self) {
        self.raw.destroy(&self.cx.raw);
        self.cx.count(false);
    }
}

struct Memory {
    allocation: Option<Allocation>,
    cx: Rc<Context>,
    staging: bool,
}

impl Drop for Memory {
    fn drop(&mut self) {
        self.cx
            .memory
            .borrow_mut()
            .as_mut()
            .unwrap()
            .pool(self.staging)
            .free(self.allocation.take().unwrap())
            .expect("live Vulkan suballocation");
        self.cx.count(false);
    }
}

pub(super) struct Buffer {
    handle: Owned<vk::Buffer>,
    memory: Memory,
    pub size: u64,
}

impl Buffer {
    pub fn raw(&self) -> vk::Buffer {
        self.handle.raw
    }
    pub fn write(&mut self, offset: usize, length: usize) -> &mut [u8] {
        &mut self
            .memory
            .allocation
            .as_mut()
            .unwrap()
            .mapped_slice_mut()
            .expect("staging allocation is mapped")[offset..offset + length]
    }
    pub fn read(&self, offset: usize, length: usize) -> &[u8] {
        &self
            .memory
            .allocation
            .as_ref()
            .unwrap()
            .mapped_slice()
            .expect("readback allocation is mapped")[offset..offset + length]
    }
}

pub(super) struct Image {
    handle: Owned<vk::Image>,
    _memory: Memory,
}

impl Image {
    pub fn raw(&self) -> vk::Image {
        self.handle.raw
    }
}

pub(super) struct Encoder {
    cmd: vk::CommandBuffer,
    pub cx: Rc<Context>,
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: Unsubmitted encoders or completed submissions may free their buffer.
        unsafe { self.cx.raw.free_command_buffers(self.cx.pool, &[self.cmd]) };
        self.cx.count(false);
    }
}

macro_rules! create {
    ($($name:ident : $method:ident ($info:ident) -> $handle:ident),+ $(,)?) => {
        impl Context {$(
            pub fn $name(self: &Rc<Self>, info: &vk::$info<'_>) -> Result<Owned<vk::$handle>> {
                // SAFETY: The checked descriptor borrows its live inputs from this device.
                unsafe { self.raw.$method(info, None) }.map(|raw| Owned::new(raw, self))
            }
        )+}
    };
}
create! {
    view: create_image_view(ImageViewCreateInfo) -> ImageView,
    sampler: create_sampler(SamplerCreateInfo) -> Sampler,
    pipeline_layout: create_pipeline_layout(PipelineLayoutCreateInfo) -> PipelineLayout,
    shader: create_shader_module(ShaderModuleCreateInfo) -> ShaderModule,
    descriptor_pool: create_descriptor_pool(DescriptorPoolCreateInfo) -> DescriptorPool,
}

pub(super) enum Descriptor {
    Buffer(vk::DescriptorBufferInfo),
    Image(vk::DescriptorImageInfo),
}

impl Context {
    pub fn set_layout(
        self: &Rc<Self>,
        info: &vk::DescriptorSetLayoutCreateInfo<'_>,
    ) -> Result<Owned<vk::DescriptorSetLayout>> {
        let mut support = vk::DescriptorSetLayoutSupport::default();
        // SAFETY: The info points to typed bindings on this device, and support is queried first.
        unsafe {
            self.raw
                .get_descriptor_set_layout_support(info, &mut support);
            if support.supported == vk::FALSE {
                return Err(vk::Result::ERROR_FEATURE_NOT_PRESENT);
            }
            self.raw
                .create_descriptor_set_layout(info, None)
                .map(|raw| Owned::new(raw, self))
        }
    }

    pub fn descriptor_set(
        &self,
        pool: vk::DescriptorPool,
        layout: vk::DescriptorSetLayout,
        slots: &[(u32, vk::DescriptorType, Descriptor)],
    ) -> Result<vk::DescriptorSet> {
        let layouts = [layout];
        let info = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(pool)
            .set_layouts(&layouts);
        // SAFETY: The retiring group owns the pool and references every descriptor resource.
        unsafe {
            let set = self.raw.allocate_descriptor_sets(&info)?[0];
            let writes: Vec<_> = slots
                .iter()
                .map(|(slot, kind, desc)| {
                    let write = vk::WriteDescriptorSet::default()
                        .dst_set(set)
                        .dst_binding(*slot)
                        .descriptor_type(*kind);
                    match desc {
                        Descriptor::Buffer(info) => write.buffer_info(std::slice::from_ref(info)),
                        Descriptor::Image(info) => write.image_info(std::slice::from_ref(info)),
                    }
                })
                .collect();
            self.raw.update_descriptor_sets(&writes, &[]);
            Ok(set)
        }
    }

    pub fn pipeline(
        self: &Rc<Self>,
        info: vk::GraphicsPipelineCreateInfo<'_>,
    ) -> Result<Owned<vk::Pipeline>> {
        // SAFETY: Checked pipeline layout, formats and shader entries belong to this device.
        unsafe {
            match self
                .raw
                .create_graphics_pipelines(self.cache, &[info], None)
            {
                Ok(p) => Ok(Owned::new(p[0], self)),
                Err((partial, error)) => {
                    for p in partial {
                        self.raw.destroy_pipeline(p, None);
                    }
                    Err(error)
                }
            }
        }
    }
}

impl Encoder {
    pub fn barrier(
        &self,
        buffers: &[vk::BufferMemoryBarrier2<'_>],
        images: &[vk::ImageMemoryBarrier2<'_>],
    ) {
        #[cfg(test)]
        let (buffers, images) = &self.cx.trace.borrow_mut().barriers(buffers, images);
        let info = vk::DependencyInfo::default()
            .buffer_memory_barriers(buffers)
            .image_memory_barriers(images);
        // SAFETY: Barriers are outside rendering, from tracked scopes on the only queue family.
        unsafe { self.cx.raw.cmd_pipeline_barrier2(self.cmd, &info) };
    }

    pub fn zero_buffer(&self, buffer: &Buffer) {
        // SAFETY: The entire buffer is aligned to four bytes and has transfer-destination usage.
        unsafe {
            self.cx
                .raw
                .cmd_fill_buffer(self.cmd, buffer.raw(), 0, vk::WHOLE_SIZE, 0)
        };
    }

    pub fn zero_image(&self, image: &Image, range: vk::ImageSubresourceRange) {
        let target = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
        // SAFETY: The range is allocated and tracked as a transfer destination. The aspect determines the clear command.
        unsafe {
            if range.aspect_mask == vk::ImageAspectFlags::DEPTH {
                self.cx.raw.cmd_clear_depth_stencil_image(
                    self.cmd,
                    image.raw(),
                    target,
                    &vk::ClearDepthStencilValue::default(),
                    &[range],
                );
            } else {
                self.cx.raw.cmd_clear_color_image(
                    self.cmd,
                    image.raw(),
                    target,
                    &vk::ClearColorValue { uint32: [0; 4] },
                    &[range],
                );
            }
        }
    }

    pub fn copy_buffer(&self, src: &Buffer, dst: &Buffer, regions: &[vk::BufferCopy]) {
        // SAFETY: The belt and destination are different buffers, with validated transfer ranges.
        unsafe {
            self.cx
                .raw
                .cmd_copy_buffer(self.cmd, src.raw(), dst.raw(), regions)
        };
        #[cfg(test)]
        self.cx
            .trace
            .borrow_mut()
            .buffer_copy_bytes
            .extend(regions.iter().map(|r| r.size));
    }

    pub fn write_image(&self, src: &Buffer, dst: &Image, region: vk::BufferImageCopy) {
        // SAFETY: The chosen subresource is in transfer-destination layout and the belt span covers its rows.
        unsafe {
            self.cx.raw.cmd_copy_buffer_to_image(
                self.cmd,
                src.raw(),
                dst.raw(),
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
            );
        }
    }

    pub fn read_image(&self, src: &Image, dst: &Buffer, region: vk::BufferImageCopy) {
        // SAFETY: The chosen subresource is in transfer-source layout and the readback buffer covers its rows.
        unsafe {
            self.cx.raw.cmd_copy_image_to_buffer(
                self.cmd,
                src.raw(),
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                dst.raw(),
                &[region],
            );
        }
    }

    pub fn start_pass(&self, info: &vk::RenderingInfo<'_>) {
        #[cfg(test)]
        if self.cx.trace.borrow().seed == crate::trace::Seed::ObjectPerPass {
            drop(self.cx.sampler(&vk::SamplerCreateInfo::default()));
        }
        // SAFETY: Attachment layouts and hazards were resolved before starting dynamic rendering.
        unsafe { self.cx.raw.cmd_begin_rendering(self.cmd, info) };
    }

    pub fn end_pass(&self) {
        // SAFETY: The validated pass started rendering on this command buffer.
        unsafe { self.cx.raw.cmd_end_rendering(self.cmd) };
    }

    pub fn viewport(&self, v: vk::Viewport) {
        // SAFETY: The viewport was checked against the device limits before encoding.
        unsafe { self.cx.raw.cmd_set_viewport(self.cmd, 0, &[v]) };
    }

    pub fn scissor(&self, v: vk::Rect2D) {
        // SAFETY: The rectangle was checked against the active render area before encoding.
        unsafe { self.cx.raw.cmd_set_scissor(self.cmd, 0, &[v]) };
    }

    pub fn bind_pipeline(&self, pipeline: vk::Pipeline) {
        // SAFETY: The staged pipeline is live and compatible with this graphics pass.
        unsafe {
            self.cx
                .raw
                .cmd_bind_pipeline(self.cmd, vk::PipelineBindPoint::GRAPHICS, pipeline)
        };
    }

    pub fn bind_set(&self, layout: vk::PipelineLayout, slot: u32, set: vk::DescriptorSet) {
        // SAFETY: Preflight matched the set with the pipeline layout at this slot.
        unsafe {
            self.cx.raw.cmd_bind_descriptor_sets(
                self.cmd,
                vk::PipelineBindPoint::GRAPHICS,
                layout,
                slot,
                &[set],
                &[],
            );
        }
    }

    pub fn bind_vertex(&self, slot: u32, b: &Buffer, offset: u64, size: u64) {
        // SAFETY: Preflight checked the slot and the range. Robust fetch uses the bound size.
        unsafe {
            self.cx.raw.cmd_bind_vertex_buffers2(
                self.cmd,
                slot,
                &[b.raw()],
                &[offset],
                Some(&[size]),
                None,
            );
        }
    }

    pub fn bind_index(&self, b: &Buffer, kind: vk::IndexType, offset: u64, size: u64) {
        // SAFETY: Direct index spans are checked. Indirect indexed draws require sized, robust index access.
        unsafe {
            if let Some(ext) = &self.cx.sized_indices {
                ext.cmd_bind_index_buffer2(self.cmd, b.raw(), offset, size, kind);
            } else {
                self.cx
                    .raw
                    .cmd_bind_index_buffer(self.cmd, b.raw(), offset, kind);
            }
        }
    }

    pub fn draw(&self, vertices: &exact_gpu_device::Span, instances: &exact_gpu_device::Span) {
        // SAFETY: A compatible graphics pipeline and its checked resources are bound.
        unsafe {
            self.cx.raw.cmd_draw(
                self.cmd,
                vertices.end - vertices.start,
                instances.end - instances.start,
                vertices.start,
                instances.start,
            );
        }
    }

    pub fn draw_indexed(
        &self,
        indices: &exact_gpu_device::Span,
        base: i32,
        instances: &exact_gpu_device::Span,
    ) {
        // SAFETY: The index span fits the bound range and vertex fetch uses device robustness.
        unsafe {
            self.cx.raw.cmd_draw_indexed(
                self.cmd,
                indices.end - indices.start,
                instances.end - instances.start,
                indices.start,
                base,
                instances.start,
            );
        }
    }

    pub fn draw_indirect(&self, buffer: &Buffer, offset: u64, indexed: bool) {
        // SAFETY: The aligned argument fits the buffer. Indexed indirect requires sized robust indices.
        unsafe {
            if indexed {
                self.cx
                    .raw
                    .cmd_draw_indexed_indirect(self.cmd, buffer.raw(), offset, 1, 20);
            } else {
                self.cx
                    .raw
                    .cmd_draw_indirect(self.cmd, buffer.raw(), offset, 1, 16);
            }
        }
    }
}
