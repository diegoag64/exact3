//! Display page regions at compositor resolution, independent of eye scale.
use crate::{host::Api, log, xr, Result};
use exact_game_xr::Panel;
use glam::{Mat4, Quat, Vec3};
use glow::{self as gl, HasContext};

/// A cropped region of an sRGB texture with straight alpha. Row zero
/// contains the top of the page. Increment revision when the pixels change.
/// Pose changes alone do not require a new image.
#[derive(Clone, Copy)]
pub struct PageLayer<T = gl::Texture> {
    pub panel: Panel,
    pub texture: T,
    pub revision: u64,
    /// Left, top, width and height in texture pixels.
    pub rect: [i32; 4],
    /// Draw below the projection. The game must leave a transparent opening.
    pub under: bool,
    /// The entire crop has alpha 1. The compositor can skip source-alpha blending.
    pub opaque: bool,
}

// Keep an extra margin for late head rotation. Only the side planes
// matter for quads, which need not share the game's near and far clips.
fn in_view(clip: Mat4) -> bool {
    let w = clip.row(3) * 1.15;
    for axis in [clip.row(0), clip.row(1)] {
        for plane in [w + axis, w - axis] {
            // Maximum over the local unit rectangle at z=0.
            if plane.w + 0.5 * (plane.x.abs() + plane.y.abs()) < 0. {
                return false;
            }
        }
    }
    true
}

/// Copy a top-down region into a GL quad swapchain image without CPU readback.
/// Also used to verify orientation on a headless GL context.
pub fn copy_region(
    gl: &gl::Context,
    source: gl::Texture,
    rect: [i32; 4],
    dest: gl::Texture,
) -> Result<()> {
    Blit::new(gl)?.copy(source, rect, dest)
}
struct Blit<'g> {
    gl: &'g gl::Context,
    src: gl::Framebuffer,
    dst: gl::Framebuffer,
}
impl Drop for Blit<'_> {
    fn drop(&mut self) {
        // SAFETY: these two framebuffer names belong to the session GL thread.
        unsafe {
            self.gl.delete_framebuffer(self.src);
            self.gl.delete_framebuffer(self.dst);
        }
    }
}
impl<'g> Blit<'g> {
    fn new(gl: &'g gl::Context) -> Result<Self> {
        // SAFETY: initialized and deleted on the current context.
        unsafe {
            let src = gl.create_framebuffer()?;
            let dst = match gl.create_framebuffer() {
                Ok(d) => d,
                Err(e) => {
                    gl.delete_framebuffer(src);
                    return Err(e.into());
                }
            };

            Ok(Self { gl, src, dst })
        }
    }
    fn copy(&self, source: gl::Texture, rect: [i32; 4], dest: gl::Texture) -> Result<()> {
        let gl = self.gl;
        let [x, y, w, h] = rect;
        if x < 0
            || y < 0
            || w <= 0
            || h <= 0
            || x.checked_add(w).is_none()
            || y.checked_add(h).is_none()
        {
            return Err("invalid page rectangle".into());
        }
        // SAFETY: both textures belong to the current context. Only attach the
        // destination between acquire/wait and release. Restore both bindings.
        unsafe {
            crate::eyes::begin_gl_check(gl, "page copy")?;
            let read = gl.get_parameter_framebuffer(gl::READ_FRAMEBUFFER_BINDING);
            let draw = gl.get_parameter_framebuffer(gl::DRAW_FRAMEBUFFER_BINDING);
            let (src, dst) = (self.src, self.dst);
            let scissor = gl.is_enabled(gl::SCISSOR_TEST);
            gl.disable(gl::SCISSOR_TEST);
            let mut valid = true;
            for (target, fb, tex) in [
                (gl::READ_FRAMEBUFFER, src, source),
                (gl::DRAW_FRAMEBUFFER, dst, dest),
            ] {
                gl.bind_framebuffer(target, Some(fb));
                gl.framebuffer_texture_2d(
                    target,
                    gl::COLOR_ATTACHMENT0,
                    gl::TEXTURE_2D,
                    Some(tex),
                    0,
                );
                valid &= gl.check_framebuffer_status(target) == gl::FRAMEBUFFER_COMPLETE;
            }
            if valid {
                gl.blit_framebuffer(
                    x,
                    y,
                    x + w,
                    y + h,
                    0,
                    h,
                    w,
                    0,
                    gl::COLOR_BUFFER_BIT,
                    gl::NEAREST,
                );
            }
            for target in [gl::READ_FRAMEBUFFER, gl::DRAW_FRAMEBUFFER] {
                gl.framebuffer_texture_2d(target, gl::COLOR_ATTACHMENT0, gl::TEXTURE_2D, None, 0);
            }
            gl.bind_framebuffer(gl::READ_FRAMEBUFFER, read);
            gl.bind_framebuffer(gl::DRAW_FRAMEBUFFER, draw);

            if scissor {
                gl.enable(gl::SCISSOR_TEST);
            }
            let err = gl.get_error();
            if !valid || err != gl::NO_ERROR {
                return Err(format!("page framebuffer copy failed, GL {err:#x}").into());
            }
        }
        Ok(())
    }
}
struct Image {
    chain: xr::Swapchain<Api>,
    images: Vec<u32>,
    size: [i32; 2],
    last: Option<(gl::Texture, u64, [i32; 4])>,
    filtered: bool,
    used: u64,
}
impl Image {
    fn new(session: &xr::Session<Api>, size: [i32; 2]) -> Result<Self> {
        let chain = session.create_swapchain(&xr::SwapchainCreateInfo {
            create_flags: xr::SwapchainCreateFlags::EMPTY,
            usage_flags: xr::SwapchainUsageFlags::COLOR_ATTACHMENT
                | xr::SwapchainUsageFlags::SAMPLED,
            format: gl::SRGB8_ALPHA8,
            sample_count: 1,
            width: size[0] as u32,
            height: size[1] as u32,
            face_count: 1,
            array_size: 1,
            mip_count: 1,
        })?;
        let images = chain.enumerate_images()?;
        log(false, &format!("page quad {}x{}", size[0], size[1]));
        Ok(Self {
            chain,
            images,
            size,
            last: None,
            filtered: false,
            used: 0,
        })
    }
    fn update(&mut self, blit: &Blit, page: &PageLayer) -> Result<()> {
        let gl = blit.gl;
        let key = (page.texture, page.revision, page.rect);
        if self.last == Some(key) {
            return Ok(());
        }
        let i = self.chain.acquire_image()?;
        self.chain.wait_image(xr::Duration::INFINITE)?;
        let result = match std::num::NonZeroU32::new(self.images[i as usize]) {
            Some(id) => blit.copy(page.texture, page.rect, gl::NativeTexture(id)),
            None => Err("null page image".into()),
        };
        // SAFETY: submit the copy on the session's GL thread before release.
        unsafe {
            gl.flush();
        }
        self.chain.release_image()?;
        result?;
        self.last = Some(key);
        Ok(())
    }
}

#[derive(Default)]
struct QuadRetries {
    failures: u8,
    require_scene: bool,
}

impl QuadRetries {
    fn rejected(&mut self) -> bool {
        self.failures += 1;
        self.require_scene = true;
        self.failures >= 3
    }

    fn submitted(&mut self, quads: usize) {
        // A projection completes the fallback. Only accepted, visible quads
        // prove the compositor can handle the attempted layer configuration.
        self.require_scene = false;
        if quads > 0 {
            self.failures = 0;
        }
    }
}

pub(crate) struct Pages<'g> {
    blit: Blit<'g>,
    slots: Vec<usize>,
    frame: u64,
    retries: QuadRetries,
    images: Vec<Image>,
    limit: usize,
    disabled: bool,
    settings: Option<xr::sys::CompositionLayerSettingsFB>,
}
impl<'g> Pages<'g> {
    pub(crate) fn new(
        gl: &'g gl::Context,
        instance: &xr::Instance,
        system: xr::SystemId,
        srgb: bool,
    ) -> Result<Self> {
        let limit = instance
            .system_properties(system)?
            .graphics_properties
            .max_layer_count
            .saturating_sub(1) as usize;
        let settings = instance
            .exts()
            .fb_composition_layer_settings
            .as_ref()
            .map(|_| xr::sys::CompositionLayerSettingsFB {
                ty: xr::sys::CompositionLayerSettingsFB::TYPE,
                next: std::ptr::null(),
                layer_flags: xr::sys::CompositionLayerSettingsFlagsFB::NORMAL_SUPER_SAMPLING,
            });
        Ok(Self {
            images: Vec::new(),
            blit: Blit::new(gl)?,
            slots: vec![],
            frame: 0,
            retries: QuadRetries::default(),
            limit,
            disabled: !srgb,
            settings,
        })
    }
    // Allocate likely page sizes before the first frame, without acquiring
    // or submitting an image. Failed hints can retry through normal prepare.
    pub(crate) fn reserve(&mut self, session: &xr::Session<Api>, sizes: &[[i32; 2]]) {
        if self.disabled || self.limit == 0 {
            return;
        }
        for &size in sizes.iter().take(8) {
            if size[0] <= 0 || size[1] <= 0 {
                continue;
            }
            match Image::new(session, size) {
                Ok(image) => self.images.push(image),
                Err(e) => log(false, &format!("page reservation {size:?} skipped: {e}")),
            }
        }
    }
    pub(crate) fn rejected(&mut self, reason: &dyn std::fmt::Display) {
        if self.retries.rejected() {
            self.disable(reason);
        } else {
            log(true, &format!("quad rejected, will retry: {reason}"));
        }
    }
    pub(crate) fn submitted(&mut self, quads: usize) {
        self.retries.submitted(quads);
    }
    pub(crate) fn disable(&mut self, reason: &dyn std::fmt::Display) {
        log(
            true,
            &format!("using scene panels for this session: {reason}"),
        );
        self.disabled = true;
        self.images.clear();
    }
    pub(crate) fn prepare(
        &mut self,
        session: &xr::Session<Api>,
        pages: &[PageLayer],
        eye: xr::Vector3f,
    ) -> Result<bool> {
        if self.disabled
            || self.retries.require_scene
            || pages.is_empty()
            || pages.len() > self.limit
        {
            return Ok(false);
        }
        self.frame += 1;
        self.slots.clear();
        for page in pages {
            let p = page.panel;
            let [_, _, w, h] = page.rect;
            if w <= 0 || h <= 0 || !(p.size.x > 0. && p.size.y > 0.) {
                return Err("invalid panel extent".into());
            }
            let size = [w, h];
            // Prefer the exact crop, even for duplicate pointers. A moving
            // or reordered quad does not need a new swapchain or pixel copy.
            let slot = if let Some(i) = self.images.iter().position(|a| {
                a.last.is_some_and(|(texture, revision, rect)| {
                    texture == page.texture
                        && rect == page.rect
                        && (a.used != self.frame || revision == page.revision)
                })
            }) {
                i
            } else if let Some(i) = self
                .images
                .iter()
                .position(|a| a.used != self.frame && a.size == size)
            {
                i
            } else if self.images.len() < 8.max(pages.len()) {
                self.images.push(Image::new(session, size)?);
                self.images.len() - 1
            } else {
                let i = self
                    .images
                    .iter()
                    .enumerate()
                    .filter(|(_, a)| a.used != self.frame)
                    .min_by_key(|(_, a)| a.used)
                    .ok_or("page cache exhausted")?
                    .0;
                self.images[i] = Image::new(session, size)?;
                i
            };
            self.slots.push(slot);
            let image = &mut self.images[slot];
            image.used = self.frame;
            image.update(&self.blit, page)?;
            let at = p.pose.position;
            let distance =
                ((at.x - eye.x).powi(2) + (at.y - eye.y).powi(2) + (at.z - eye.z).powi(2)).sqrt();
            // Quest 3 has about 25 display pixels per degree. Avoid blurring
            // nearby text and add hysteresis as the viewer crosses the threshold.
            let density = w as f32 * distance / (p.size.x * 1432.);
            image.filtered = density > if image.filtered { 1.3 } else { 1.5 };
        }
        Ok(true)
    }
    pub(crate) fn quads<'a>(
        &'a self,
        space: &'a xr::Space,
        pages: &[PageLayer],
        eyes: &[xr::View; 2],
    ) -> Vec<(bool, xr::CompositionLayerQuad<'a, Api>)> {
        let views = eyes
            .each_ref()
            .map(|eye| crate::scene::camera(eye, 0.01, 100.));
        pages
            .iter()
            .zip(self.slots.iter().map(|&slot| &self.images[slot]))
            .filter_map(|(page, image)| {
                let p = page.panel;
                let t = p.pose.position;
                let q = p.pose.rotation.normalize();
                let model = Mat4::from_scale_rotation_translation(
                    Vec3::new(p.size.x, p.size.y, 1.),
                    Quat::from_xyzw(q.x, q.y, q.z, q.w),
                    Vec3::new(t.x, t.y, t.z),
                );
                if !views.iter().any(|v| in_view(*v * model)) {
                    return None;
                }
                let [width, height] = image.size;
                let quad = xr::CompositionLayerQuad::new()
                    .space(space)
                    .eye_visibility(xr::EyeVisibility::BOTH)
                    .layer_flags(if page.opaque {
                        xr::CompositionLayerFlags::EMPTY
                    } else {
                        xr::CompositionLayerFlags::BLEND_TEXTURE_SOURCE_ALPHA
                            | xr::CompositionLayerFlags::UNPREMULTIPLIED_ALPHA
                    })
                    .pose(xr::Posef {
                        position: xr::Vector3f {
                            x: t.x,
                            y: t.y,
                            z: t.z,
                        },
                        orientation: xr::Quaternionf {
                            x: q.x,
                            y: q.y,
                            z: q.z,
                            w: q.w,
                        },
                    })
                    .size(xr::Extent2Df {
                        width: p.size.x,
                        height: p.size.y,
                    })
                    .sub_image(
                        xr::SwapchainSubImage::new()
                            .swapchain(&image.chain)
                            .image_rect(xr::Rect2Di {
                                offset: xr::Offset2Di { x: 0, y: 0 },
                                extent: xr::Extent2Di { width, height },
                            }),
                    );
                let quad = if let Some(extra) = self.settings.as_ref().filter(|_| image.filtered) {
                    let mut raw = quad.into_raw();
                    raw.next = std::ptr::from_ref(extra).cast();
                    // SAFETY: settings, space and swapchain outlive this submission.
                    unsafe { xr::CompositionLayerQuad::from_raw(raw) }
                } else {
                    quad
                };
                Some((page.under, quad))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_partial_panels_and_a_margin_for_timewarp() {
        let clip =
            glam::camera::rh::proj::opengl::perspective(std::f32::consts::FRAC_PI_2, 1., 0.1, 10.);
        let at = |x, y, z| clip * Mat4::from_translation(Vec3::new(x, y, z));
        assert!(in_view(at(1.49, 0., -1.)));
        assert!(in_view(at(0., 1.6, -1.)));
        assert!(!in_view(at(1.7, 0., -1.)));
        assert!(!in_view(at(0., -2., -1.)));
        assert!(!in_view(at(0., 0., 1.)));
        assert!(in_view(at(0., 0., -30.)));
    }
}

#[test]
fn culled_pages_and_fallback_frames_do_not_reset_quad_failures() {
    let mut retries = QuadRetries::default();
    for attempt in 1..=3 {
        assert_eq!(retries.rejected(), attempt == 3);
        assert!(retries.require_scene);
        retries.submitted(0); // scene fallback
        assert!(!retries.require_scene);
        retries.submitted(0); // every quad was culled
    }
    let mut retries = QuadRetries::default();
    for _ in 0..4 {
        assert!(!retries.rejected());
        retries.submitted(0);
        retries.submitted(1);
    }
}
