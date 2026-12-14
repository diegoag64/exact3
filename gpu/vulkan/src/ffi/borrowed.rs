//! A runtime lends a color attachment for one queue submission.
use super::{Encoder, PresentDrawer, PresentRotation, PresentTransient};
use crate::VulkanDevice;
use ash::vk;
use exact_gpu_device::{
    ColorLoad, Command, Frame, Handle, PresentTarget, ResourceChanges, Size, Store, SubmissionId,
    TextureView,
};

fn covers(size: Size, map: Size, texel: vk::Extent2D) -> bool {
    texel.width > 0
        && texel.height > 0
        && map.width >= size.width.div_ceil(texel.width)
        && map.height >= size.height.div_ceil(texel.height)
}

/// One full, unscaled RGBA8 sRGB copy into a borrowed single-layer image.
#[derive(Clone)]
pub struct ImageCrop {
    pub source: Handle<exact_gpu_device::Texture>,
    pub region: exact_gpu_device::Rect,
    pub destination: vk::Image,
}

pub(crate) struct Direct<'a> {
    pub crops: &'a [ImageCrop],
    density: Option<vk::Image>,
    image: vk::Image,
    format: vk::Format,
    size: Size,
    view: Handle<TextureView>,
}

#[derive(Clone, Copy)]
pub(crate) struct Binding {
    pub density: Option<vk::Image>,
    pub image: vk::Image,
    pub texture: u32,
    pub view: u32,
}

impl Direct<'_> {
    pub(crate) fn bind(self, changes: &mut ResourceChanges) -> Result<Binding, String> {
        let (texture, desc) = changes.take_frame_attachment(self.view)?;
        if desc.size != self.size || crate::convert::format(desc.format) != self.format {
            return Err("direct attachment size or format differs from the runtime image".into());
        }
        Ok(Binding {
            density: self.density,
            image: self.image,
            texture: texture.index,
            view: self.view.index,
        })
    }
}

pub(crate) struct Target {
    image: vk::Image,
    format: vk::Format,
    size: Size,
    pub(crate) timing: Option<u32>,
}

fn check_target(
    image: vk::Image,
    format: vk::Format,
    size: Size,
    layers: u32,
    mask: u32,
) -> Result<(), String> {
    if image == vk::Image::null()
        || size.width == 0
        || size.height == 0
        || layers != mask.count_ones().max(1)
        || !matches!(
            format,
            vk::Format::R8G8B8A8_SRGB | vk::Format::B8G8R8A8_SRGB
        )
    {
        return Err(
            "direct rendering requires a nonempty sRGB image matching the device view count".into(),
        );
    }
    Ok(())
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
    pub fn new_multiview(
        requested: exact_gpu_device::Capabilities,
        validation: bool,
    ) -> Result<Self, String> {
        let mut selected = super::VulkanAdapter::configured::<crate::presentation_mode::Plain>(
            validation, true, requested, None,
        )?;
        selected.adapter.enable_stereo(&selected.instance)?;
        selected.open()
    }

    /// Render or resolve one clearing pass into an acquired attachment.
    /// Declare its single-sample texture and sole view afresh on each call.
    /// Store the color directly or discard the multisample source after the
    /// in-pass resolve. Depth-only passes may precede this color pass.
    /// Omit Present in either case.
    ///
    /// # Safety
    /// Supply an exclusively acquired, single-sample 2D color attachment on
    /// this device. Its size, format and layer count must match the arguments
    /// and prior contents must be discardable. Synchronize on the bound queue
    /// and keep it live until drain_images, even on error. Successful draws
    /// leave every layer of mip zero in COLOR_ATTACHMENT_OPTIMAL.
    /// When the provider requests implicit resolve, multisample resolve
    /// destinations must carry MULTISAMPLED_RENDER_TO_SINGLE_SAMPLED_EXT
    /// and their format must support the pass sample count.
    pub unsafe fn submit_direct(
        &mut self,
        id: SubmissionId,
        frame: &Frame,
        image: vk::Image,
        format: vk::Format,
        size: Size,
        layers: u32,
    ) -> Result<(), String> {
        self.direct_pass(id, frame, (image, format, size, layers), None, &[])
    }

    /// Render to a two-layer attachment with a matching fragment density map.
    ///
    /// # Safety
    /// The requirements of [Self::submit_direct] apply to the color image.
    /// The matching map must be a live two-layer RG8_UNORM density image of
    /// the stated extent in FRAGMENT_DENSITY_MAP_OPTIMAL_EXT. Keep it readable
    /// from command recording through completion and alive until drain_images.
    pub unsafe fn submit_with_density(
        &mut self,
        id: SubmissionId,
        frame: &Frame,
        image: vk::Image,
        format: vk::Format,
        size: Size,
        map: (vk::Image, Size),
    ) -> Result<(), String> {
        self.direct_pass(id, frame, (image, format, size, 2), Some(map), &[])
    }

    /// Submit the projection and any changed mono images together on the bound queue.
    ///
    /// # Safety
    /// Follow the color and optional map contracts of [Self::submit_direct] and
    /// [Self::submit_with_density]. Each destination must be exclusive, disjoint
    /// from all other images, single-sampled RGBA8 sRGB, and exactly the size
    /// of its region. It needs TRANSFER_DST and COLOR_ATTACHMENT usage. Retain
    /// it until drain_images. Success leaves it in COLOR_ATTACHMENT_OPTIMAL.
    pub unsafe fn submit_direct_with_crops(
        &mut self,
        id: SubmissionId,
        frame: &Frame,
        target: (vk::Image, vk::Format, Size, u32),
        density: Option<(vk::Image, Size)>,
        crops: &[ImageCrop],
    ) -> Result<(), String> {
        self.direct_pass(id, frame, target, density, crops)
    }

    fn direct_pass(
        &mut self,
        id: SubmissionId,
        frame: &Frame,
        target: (vk::Image, vk::Format, Size, u32),
        map: Option<(vk::Image, Size)>,
        crops: &[ImageCrop],
    ) -> Result<(), String> {
        let (image, format, size, layers) = target;
        check_target(image, format, size, layers, self.cx.view_mask)?;
        if let Some((density, extent)) = map {
            let texel = self
                .cx
                .density_texel
                .ok_or("fragment density maps were not enabled")?;
            if layers != 2
                || density == vk::Image::null()
                || density == image
                || !covers(size, extent, texel)
            {
                return Err("missing or undersized fragment density map".into());
            }
        }
        let density = map.map(|m| m.0);
        for (i, crop) in crops.iter().enumerate() {
            let dst = crop.destination;
            if dst == vk::Image::null()
                || dst == image
                || Some(dst) == density
                || crops[..i].iter().any(|c| c.destination == dst)
            {
                return Err("invalid or duplicate borrowed destination".into());
            }
            if crop.source.generation != self.table.generation ||
                frame.commands.iter().any(|c| matches!(c, Command::Destroy(exact_gpu_device::Kind::Texture, h) if h.index == crop.source.index)) {
                return Err("stale crop source".into());
            }
        }
        let mut selected = None;
        for command in &frame.commands {
            match command {
                Command::BeginRenderPass(pass)
                    if selected.is_none() && pass.colors.is_empty() && pass.depth.is_some() => {}
                Command::BeginRenderPass(pass) => {
                    let [color] = pass.colors.as_slice() else {
                        return Err("direct rendering requires one color attachment".into());
                    };
                    if selected.is_some() || !matches!(color.load, ColorLoad::Clear(_)) {
                        return Err("direct rendering requires one clearing pass".into());
                    }
                    selected = Some(match (color.resolve, color.store) {
                        (None, Store::Store) => color.view,
                        (Some(target), Store::Discard) => target,
                        _ => return Err(
                            "store direct color or discard the multisample source after resolve"
                                .into(),
                        ),
                    });
                }
                Command::Present { .. } => {
                    return Err("omit Present for a direct attachment".into());
                }
                _ => {}
            }
        }
        let view = selected.ok_or("missing direct render pass")?;
        let serial = self.serial;
        self.run(
            id,
            frame,
            None,
            Some(Direct {
                crops,
                density,
                image,
                format,
                size,
                view,
            }),
        )
        .map_err(|r| r.reason)?;
        self.surface_live()?;
        if self.serial == serial {
            return Err("direct frame was not submitted".into());
        }
        Ok(())
    }

    /// Draw the frame's single SharedTexture presentation into a borrowed
    /// single-sample sRGB attachment. Success means submitted on the bound
    /// queue. Normal replies are available via Device::poll.
    ///
    /// # Safety
    /// Supply a live non-aliasing 2D color attachment on this device with
    /// exactly this size and format. Mip and layer zero must be exclusively
    /// acquired for the graphics queue, with prior contents discardable.
    /// Synchronize subsequent access with that queue. Keep the image alive
    /// until [Self::drain_images] succeeds, including after a failed submission.
    /// On success the final layout is COLOR_ATTACHMENT_OPTIMAL.
    pub unsafe fn submit_to_image(
        &mut self,
        id: SubmissionId,
        frame: &Frame,
        image: vk::Image,
        format: vk::Format,
        size: Size,
    ) -> Result<(), String> {
        // SAFETY: The attachment contract is identical for both entry points.
        unsafe { self.submit_to_image_with_timing(id, frame, image, format, size, None) }
    }

    /// With a timing id, emit an additional PassTime reply for the final
    /// presentation draw. The id must be distinct within this submission.
    ///
    /// # Safety
    /// The caller must uphold the attachment and synchronization contract of
    /// [Self::submit_to_image].
    pub unsafe fn submit_to_image_with_timing(
        &mut self,
        id: SubmissionId,
        frame: &Frame,
        image: vk::Image,
        format: vk::Format,
        size: Size,
        timing: Option<u32>,
    ) -> Result<(), String> {
        if self.cx.view_mask != 0 {
            return Err("a multiview device requires a two-layer destination".into());
        }
        self.submit_attachment(id, frame, image, format, size, timing)
    }

    /// Submit one two-view scene and draw each layer into its corresponding
    /// layer of the runtime image. The optional timestamp covers both draws.
    ///
    /// # Safety
    /// As for [Self::submit_to_image], with an exclusive two-layer image.
    /// Both layers must satisfy the lifetime and synchronization contract.
    pub unsafe fn submit_to_stereo_image(
        &mut self,
        id: SubmissionId,
        frame: &Frame,
        image: vk::Image,
        format: vk::Format,
        size: Size,
        timing: Option<u32>,
    ) -> Result<(), String> {
        if self.cx.view_mask != 3 {
            return Err("open a two-view Vulkan device for stereo presentation".into());
        }
        self.submit_attachment(id, frame, image, format, size, timing)
    }

    fn submit_attachment(
        &mut self,
        id: SubmissionId,
        frame: &Frame,
        image: vk::Image,
        format: vk::Format,
        size: Size,
        timing: Option<u32>,
    ) -> Result<(), String> {
        if let Some(pass) = timing {
            if self.timestamps.is_none() {
                return Err("presentation timing requires TIMESTAMP_QUERIES".into());
            }
            if frame.commands.iter().any(|cmd| match cmd {
                Command::BeginRenderPass(p) => p.pass == pass,
                Command::BeginComputePass(p) => p.pass == pass,
                _ => false,
            }) {
                return Err("presentation timing id conflicts with an existing pass".into());
            }
        }
        if image == vk::Image::null()
            || size.width == 0
            || size.height == 0
            || !matches!(
                format,
                vk::Format::R8G8B8A8_SRGB | vk::Format::B8G8R8A8_SRGB
            )
        {
            return Err("provide a nonempty RGBA8 or BGRA8 sRGB color attachment".into());
        }
        check_presentation(frame)?;
        let serial = self.serial;
        self.run(
            id,
            frame,
            Some(Target {
                image,
                format,
                size,
                timing,
            }),
            None,
        )
        .map_err(|r| r.reason)?;
        self.surface_live()?;
        if self.serial == serial {
            return Err("borrowed image was not submitted".into());
        }
        Ok(())
    }

    /// Finish work a runtime submitted on the shared queue before the first
    /// application image. Use only between runtime calls with exclusive queue
    /// access. A timeout ends this generation. Never use for frame pacing.
    #[cfg(feature = "runtime-creation")]
    pub fn wait_runtime_queue(&mut self) -> Result<(), String> {
        self.surface_live()?;
        if !self.cx.instance.external {
            return Err("a runtime-owned queue is required".into());
        }
        let until = std::time::Instant::now() + crate::present::BOUND;
        self.cx.idle_until(until).map_err(|error| {
            let reason = format!("wait for runtime queue: {error:?}");
            self.mark_lost(reason.clone());
            reason
        })
    }

    /// Wait for outstanding submissions and release their attachment views
    /// before the owner destroys the images. Do this at teardown, once.
    pub fn drain_images(&mut self) -> Result<(), String> {
        if self.cx.idle_wait.borrow().is_some() {
            return Err("runtime queue wait still pending".into());
        }
        while !self.flight.is_empty() {
            let pending = self.flight.len();
            self.wait_oldest()?;
            self.reap()
                .map_err(|e| format!("retire Vulkan image views: {e:?}"))?;
            if self.flight.len() == pending {
                return Err("Vulkan completion did not retire the oldest image".into());
            }
        }
        Ok(())
    }
}

fn check_presentation(frame: &Frame) -> Result<(), String> {
    let mut targets = frame.commands.iter().filter_map(|c| match c {
        Command::Present { target } => Some(target),
        _ => None,
    });
    match (targets.next(), targets.next()) {
        (Some(PresentTarget::SharedTexture(_)), None) => Ok(()),
        _ => Err("present exactly one shared texture to the borrowed image".into()),
    }
}

impl Target {
    pub(crate) fn draw(
        self,
        encoder: &Encoder,
        drawer: &mut PresentDrawer,
        src: vk::Image,
        format: vk::Format,
        held: &mut Vec<PresentTransient>,
    ) -> super::Result<u64> {
        let layers = encoder.cx.view_mask.count_ones().max(1);
        let attachment = vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
            .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
            .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(self.image)
            .subresource_range(
                vk::ImageSubresourceRange::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .level_count(1)
                    .layer_count(layers),
            );
        let barriers = encoder.barrier(&[], &[attachment]);
        for layer in 0..layers {
            let view = encoder.cx.color_layer(self.image, self.format, layer)?;
            let mut lease = drawer.draw(
                encoder,
                src,
                layer,
                format,
                view.raw,
                self.format,
                self.size,
                PresentRotation::Deg0,
            )?;
            lease.destination = Some(view);
            held.push(lease);
        }
        Ok(barriers)
    }
}

#[cfg(test)]
mod tests;
