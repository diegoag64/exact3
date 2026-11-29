//! Host-owned layer configuration and late drawable acquisition (LLP 1187 D4.2).
use super::*;
use objc2_core_foundation::CGSize;
use objc2_core_graphics::CGColorSpace;
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, Debug)]
pub struct MetalSurfaceConfig {
    pub width: u32,
    pub height: u32,
    pub format: Format,
    pub allows_next_drawable_timeout: bool,
}

#[derive(Default)]
pub(super) enum NextDrawable {
    #[default]
    NextFromLayer,
    DisplayLink(Option<Obj<dyn CAMetalDrawable>>),
}
pub struct MetalSurface {
    pub(super) layer: Retained<CAMetalLayer>,
    config: MetalSurfaceConfig,
    pub(super) source: NextDrawable,
    pub(super) snapshot: Option<Obj<dyn MTLTexture>>,
    first_picture_presented: Arc<AtomicBool>,
    pub(super) pacing: pacing::Paced,
    pub(super) presentations: Option<Presentations>,
    /// The token on the layer that keeps any other attachment off it.
    claim: Option<pacing::Claim>,
    /// The readback the next present takes of its drawable.
    pub(super) read: Option<ReadbackId>,
    /// A drawable held across a resize is presented, whatever its extent.
    #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
    pub(super) stale: bool,
}
pub(super) type Presentations = Arc<std::sync::Mutex<Vec<pacing::Presented>>>;

type SurfaceDrawable = (Obj<dyn CAMetalDrawable>, Obj<dyn MTLTexture>);

impl MetalSurface {
    /// The layer's own `nextDrawable` is called only when no link holds the layer.
    fn next_drawable(&self) -> Option<Obj<dyn CAMetalDrawable>> {
        match &self.source {
            NextDrawable::NextFromLayer if self.pacing.layer_free() => self.layer.nextDrawable(),
            NextDrawable::NextFromLayer => None,
            NextDrawable::DisplayLink(update) => update.clone(),
        }
    }
    pub(super) fn drawable_known_missing(&self) -> bool {
        match self.source {
            NextDrawable::NextFromLayer => !self.pacing.layer_free(),
            NextDrawable::DisplayLink(ref update) => update.is_none(),
        }
    }
    /// After a frame: the next one takes the layer's `nextDrawable` only once
    /// no link holds the layer.
    pub(super) fn submitted(&mut self) {
        let _ = self.settle();
        self.read = None;
        self.source = match self.pacing {
            pacing::Paced::Link(_) => NextDrawable::DisplayLink(None),
            _ => NextDrawable::NextFromLayer,
        };
    }
    /// Presents through `nextDrawable`, waiting at most the layer's timeout.
    pub(super) fn fall_back(&mut self, reason: &'static str) -> Result<(), String> {
        self.pacing = pacing::Paced::Off(reason);
        ffi::native("enable the layer's timeout", || {
            self.layer.setAllowsNextDrawableTimeout(true)
        })
    }
    /// A stopped link that has let go of the layer leaves it on `nextDrawable`;
    /// one that could not is reported, and the layer acquires nothing more.
    pub(super) fn settle(&mut self) -> Result<(), String> {
        let pacing::Paced::Stopping(pacer, reason) = &mut self.pacing else {
            return Ok(());
        };
        let reason = *reason;
        match pacer.detached() {
            None => Ok(()),
            Some(Ok(())) => self.fall_back(reason),
            Some(Err(failure)) => {
                self.pacing = pacing::Paced::Undetached(failure.clone());
                Err(failure)
            }
        }
    }
    /// Stops a running link. The frame that follows presents nothing, and the
    /// layer returns to `nextDrawable` once the link reports it let go.
    pub(super) fn stop_link(&mut self, reason: &'static str) -> Result<(), String> {
        if let pacing::Paced::Link(_) = self.pacing {
            let pacing::Paced::Link(pacer) =
                std::mem::replace(&mut self.pacing, pacing::Paced::Off(reason))
            else {
                unreachable!()
            };
            pacer.stop();
            self.pacing = pacing::Paced::Stopping(pacer, reason);
            self.source = NextDrawable::DisplayLink(None);
            // Once the link lets go, the layer's nextDrawable waits at most its timeout.
            ffi::native("enable the layer's timeout", || {
                self.layer.setAllowsNextDrawableTimeout(true)
            })?;
        }
        if let pacing::Paced::Stopping(pacer, _) = &mut self.pacing {
            #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
            if pacer.seed() == pacing_tests::PacingSeed::Unjoined {
                return Ok(());
            }
            pacer.wait_detached(STOP_WAIT);
        }
        self.settle()
    }
    pub(super) fn format(&self) -> Format {
        self.config.format
    }
    pub fn first_picture_presented(&self) -> bool {
        self.first_picture_presented.load(Ordering::Acquire)
    }
    pub(super) fn acquire(&self) -> Result<Option<SurfaceDrawable>, &'static str> {
        let Some(drawable) = self.next_drawable() else {
            return Ok(None);
        };
        let texture =
            ffi::drawable_texture(&drawable).ok_or("Metal drawable texture unavailable")?;
        let layer = ffi::drawable_layer(&drawable).ok_or("Metal drawable layer unavailable")?;
        #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
        let any_extent = self.stale;
        #[cfg(not(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions)))]
        let any_extent = false;
        // A host update may still carry a drawable from before a resize or reattachment.
        if !std::ptr::eq(&*layer, &*self.layer)
            || (!any_extent
                && (texture.width() != self.config.width as usize
                    || texture.height() != self.config.height as usize))
            || texture.pixelFormat() != pixel_format(self.config.format)
            || texture.textureType() != MTLTextureType::Type2D
            || texture.sampleCount() != 1
            || texture.isFramebufferOnly()
        {
            return Ok(None);
        }
        Ok(Some((drawable, texture)))
    }
    pub(super) fn present(
        &self,
        cmd: &ProtocolObject<dyn MTLCommandBuffer>,
        drawable: &ProtocolObject<dyn CAMetalDrawable>,
        submission: SubmissionId,
    ) {
        let drawable = ProtocolObject::from_ref(drawable);
        if !self.first_picture_presented() {
            ffi::on_presented(cmd, drawable, self.first_picture_presented.clone());
        }
        if let Some(log) = &self.presentations {
            ffi::record_presented(drawable, log.clone(), submission);
        }
        cmd.presentDrawable(drawable);
    }
}
/// How long a stop waits for the link to report that it let go of the layer.
/// A link that has delivered an update lets go within it; one that has not
/// lets go after its first update, and its layer meanwhile acquires nothing.
const STOP_WAIT: std::time::Duration = std::time::Duration::from_millis(50);

impl Drop for MetalSurface {
    /// Stops the link and releases the layer for another attachment once no
    /// link holds it: here, or on the pacing thread after its link lets go.
    /// A layer whose link could not be detached stays claimed.
    fn drop(&mut self) {
        let _ = self.stop_link("the layer was detached");
        let Some(claim) = self.claim.take() else {
            return;
        };
        let free = match &self.pacing {
            pacing::Paced::Off(_) => Some(claim),
            pacing::Paced::Stopping(pacer, _) => match pacer.orphan(claim) {
                Some((claim, true)) => Some(claim),
                _ => None,
            },
            _ => None,
        };
        if let Some(claim) = free {
            let _ = ffi::native("release layer", || ffi::release_layer(&self.layer, &claim));
        }
    }
}

struct LayerSettings {
    device: Option<Obj<dyn MTLDevice>>,
    format: MTLPixelFormat,
    colorspace: Option<Retained<CGColorSpace>>,
    framebuffer_only: bool,
    timeout: bool,
    extent: CGSize,
}

impl LayerSettings {
    fn read(layer: &CAMetalLayer) -> Self {
        Self {
            device: layer.device(),
            format: layer.pixelFormat(),
            colorspace: layer.colorspace(),
            framebuffer_only: layer.framebufferOnly(),
            timeout: layer.allowsNextDrawableTimeout(),
            extent: layer.drawableSize(),
        }
    }
    fn apply(&self, layer: &CAMetalLayer) {
        layer.setDrawableSize(self.extent);
        layer.setPixelFormat(self.format);
        layer.setColorspace(self.colorspace.as_deref());
        layer.setFramebufferOnly(self.framebuffer_only);
        layer.setAllowsNextDrawableTimeout(self.timeout);
        layer.setDevice(self.device.as_deref());
    }
}

fn layer_change(
    operation: &str,
    apply: impl FnOnce(),
    rollback: impl FnOnce(),
) -> Result<(), String> {
    match ffi::native(operation, apply) {
        Ok(()) => Ok(()),
        Err(reason) => match ffi::native("restore layer", rollback) {
            Ok(()) => Err(reason),
            Err(restore) => Err(format!("{reason}; {restore}; fix: replace the layer")),
        },
    }
}

impl MetalDevice {
    pub fn metal_surface(&self, surface: SurfaceId) -> Option<&MetalSurface> {
        self.layers.get(&surface)
    }
    /// Configures the layer from the host's extent and format.
    /// The producer must render the matching format.
    pub fn attach_metal_layer(
        &mut self,
        surface: SurfaceId,
        layer: Retained<CAMetalLayer>,
        config: MetalSurfaceConfig,
    ) -> Result<(), String> {
        if self.layers.contains_key(&surface) {
            return Err("Metal layer already attached; fix: detach before attaching".into());
        }
        if ffi::native("read the layer's claim", || ffi::layer_claimed(&layer))? {
            return Err("Metal layer already attached to a device, or its display link has not let go; fix: detach it there, or retry after its link's first update".into());
        }
        self.check_extent(config.width, config.height)?;
        if !matches!(
            config.format,
            Format::Bgra8Unorm | Format::Bgra8UnormSrgb | Format::Rgba16Float
        ) {
            return Err(
                "unsupported layer format; fix: render into a BGRA8 or RGBA16Float target".into(),
            );
        }
        let (previous, colorspace) = ffi::native("prepare layer", || -> Result<_, String> {
            let colorspace = if config.format == Format::Bgra8UnormSrgb {
                Some(ffi::srgb_space().ok_or("sRGB color space unavailable")?)
            } else {
                None
            };
            Ok((LayerSettings::read(&layer), colorspace))
        })??;
        let claim = ffi::native("claim layer", || ffi::claim_layer(&layer))?;
        let release = || {
            let _ = ffi::native("release layer", || ffi::release_layer(&layer, &claim));
        };
        layer_change(
            "attach layer",
            || {
                layer.setDevice(Some(&self.raw));
                layer.setDrawableSize(CGSize::new(config.width.into(), config.height.into()));
                layer.setPixelFormat(pixel_format(config.format));
                layer.setColorspace(colorspace.as_deref());
                layer.setFramebufferOnly(false);
                layer.setAllowsNextDrawableTimeout(config.allows_next_drawable_timeout);
            },
            || previous.apply(&layer),
        )
        .inspect_err(|_| release())?;
        self.layers.insert(
            surface,
            MetalSurface {
                layer,
                config,
                source: Default::default(),
                snapshot: None,
                first_picture_presented: Default::default(),
                pacing: pacing::Paced::Off("not paced; fix: call pace_metal_layer"),
                presentations: None,
                claim: Some(claim),
                read: None,
                #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
                stale: false,
            },
        );
        self.table.attach(surface);
        Ok(())
    }
    fn check_extent(&self, width: u32, height: u32) -> Result<(), String> {
        if width.min(height) == 0 || width.max(height) > self.max_dimension {
            Err("invalid drawable extent; fix: supply supported nonzero dimensions".into())
        } else {
            Ok(())
        }
    }
    pub fn resize_metal_layer(
        &mut self,
        surface: SurfaceId,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        self.check_extent(width, height)?;
        #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
        let keeps = self.seed == tests::Seed::PresentsStale;
        let s = self
            .layers
            .get_mut(&surface)
            .ok_or("Metal layer is not attached")?;
        let before = ffi::native("read drawable size", || s.layer.drawableSize())?;
        layer_change(
            "resize layer",
            || {
                s.layer
                    .setDrawableSize(CGSize::new(width.into(), height.into()))
            },
            || s.layer.setDrawableSize(before),
        )?;
        s.config.width = width;
        s.config.height = height;
        #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
        let held = std::mem::take(&mut s.source);
        s.submitted();
        #[cfg(all(test, any(target_os = "macos", target_env = "sim"), debug_assertions))]
        if keeps {
            (s.source, s.stale) = (held, true);
        }
        if let Some(pacer) = s.pacing.pacer() {
            pacer.shared.retire();
        }
        s.snapshot = None;
        Ok(())
    }
    /// Supply the next drawable of a host's own display link, on the GPU
    /// thread. A missing drawable skips one present. Refused while the
    /// executor's link holds the layer.
    pub fn supply_next_drawable(
        &mut self,
        surface: SurfaceId,
        drawable: impl Into<Option<Obj<dyn CAMetalDrawable>>>,
    ) -> Result<(), String> {
        let s = self
            .layers
            .get_mut(&surface)
            .ok_or("Metal layer is not attached")?;
        if !matches!(s.pacing, pacing::Paced::Off(_)) {
            return Err("Metal layer is paced by the executor's display link; fix: present the drawable next_display_update hands the frame".into());
        }
        s.source = NextDrawable::DisplayLink(drawable.into());
        Ok(())
    }
    pub(super) fn check_present_texture(
        &self,
        surface: SurfaceId,
        texture: Handle<Texture>,
        created: &BTreeMap<u32, &TextureDesc>,
    ) -> Result<(), &'static str> {
        let Some(layer) = self.layers.get(&surface) else {
            return Ok(());
        };
        let desc = created
            .get(&texture.index)
            .copied()
            .or_else(
                || match self.resources.get(&(Kind::Texture as u32, texture.index)) {
                    Some(Object::Texture(t)) => Some(&t.desc),
                    _ => None,
                },
            )
            .ok_or("unknown present texture; fix: create it before presenting")?;
        // An RGBA8 picture reaches a BGRA8 layer by the conversion.
        let converted = desc.format == Format::Rgba8Unorm
            && layer.config.format == Format::Bgra8Unorm
            && self.conversion.is_some();
        if desc.size.width != layer.config.width
            || desc.size.height != layer.config.height
            || (desc.format != layer.config.format && !converted)
        {
            return Err(
                "present texture differs from layer; fix: match drawable extent and format",
            );
        }
        Ok(())
    }
}
