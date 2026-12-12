//! Display page regions at compositor resolution, independent of eye scale.
use crate::{host::Api, log, xr, Result};
use exact_game_xr::Panel;
use glow::{self as gl, HasContext};

/// A cropped region of an sRGB GL texture with straight alpha. Row zero
/// contains the top of the page. Increment revision when the pixels change.
/// Pose changes alone do not require a new image.
#[derive(Clone, Copy)]
pub struct PageLayer {
    pub panel: Panel,
    pub texture: gl::Texture,
    pub revision: u64,
    /// Left, top, width and height in texture pixels.
    pub rect: [i32; 4],
    /// Draw below the projection. The game must leave a transparent opening.
    pub under: bool,
}

/// Copy a top-down region into a GL quad swapchain image without CPU readback.
/// Also used to verify orientation on a headless GL context.
pub fn copy_region(
    gl: &gl::Context,
    source: gl::Texture,
    rect: [i32; 4],
    dest: gl::Texture,
) -> Result<()> {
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
        let read = gl.get_parameter_framebuffer(gl::READ_FRAMEBUFFER_BINDING);
        let draw = gl.get_parameter_framebuffer(gl::DRAW_FRAMEBUFFER_BINDING);
        let src = gl.create_framebuffer()?;
        let dst = match gl.create_framebuffer() {
            Ok(d) => d,
            Err(e) => {
                gl.delete_framebuffer(src);
                return Err(e.into());
            }
        };
        let scissor = gl.is_enabled(gl::SCISSOR_TEST);
        gl.disable(gl::SCISSOR_TEST);
        let mut valid = true;
        for (target, fb, tex) in [
            (gl::READ_FRAMEBUFFER, src, source),
            (gl::DRAW_FRAMEBUFFER, dst, dest),
        ] {
            gl.bind_framebuffer(target, Some(fb));
            gl.framebuffer_texture_2d(target, gl::COLOR_ATTACHMENT0, gl::TEXTURE_2D, Some(tex), 0);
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
        gl.bind_framebuffer(gl::READ_FRAMEBUFFER, read);
        gl.bind_framebuffer(gl::DRAW_FRAMEBUFFER, draw);
        gl.delete_framebuffer(src);
        gl.delete_framebuffer(dst);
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

struct Image {
    chain: xr::Swapchain<Api>,
    images: Vec<u32>,
    size: [i32; 2],
    last: Option<(gl::Texture, u64, [i32; 4])>,
    filtered: bool,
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
        })
    }
    fn update(&mut self, gl: &gl::Context, page: &PageLayer) -> Result<()> {
        let key = (page.texture, page.revision, page.rect);
        if self.last == Some(key) {
            return Ok(());
        }
        let i = self.chain.acquire_image()?;
        self.chain.wait_image(xr::Duration::INFINITE)?;
        let result = match std::num::NonZeroU32::new(self.images[i as usize]) {
            Some(id) => copy_region(gl, page.texture, page.rect, gl::NativeTexture(id)),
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

pub(crate) struct Pages {
    images: Vec<Image>,
    limit: usize,
    disabled: bool,
    settings: Option<xr::sys::CompositionLayerSettingsFB>,
}
impl Pages {
    pub(crate) fn new(instance: &xr::Instance, system: xr::SystemId) -> Result<Self> {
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
            limit,
            disabled: false,
            settings,
        })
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
        gl: &gl::Context,
        session: &xr::Session<Api>,
        pages: &[PageLayer],
        eye: xr::Vector3f,
    ) -> Result<bool> {
        if self.disabled || pages.is_empty() || pages.len() > self.limit {
            return Ok(false);
        }
        for (i, page) in pages.iter().enumerate() {
            let p = page.panel;
            let [_, _, w, h] = page.rect;
            if w <= 0 || h <= 0 || !(p.size.x > 0. && p.size.y > 0.) {
                return Err("invalid panel extent".into());
            }
            let size = [w, h];
            if i == self.images.len() {
                self.images.push(Image::new(session, size)?);
            }
            let image = &mut self.images[i];
            if image.size != size {
                *image = Image::new(session, size)?;
            }
            image.update(gl, page)?;
            let at = p.pose.position;
            let distance =
                ((at.x - eye.x).powi(2) + (at.y - eye.y).powi(2) + (at.z - eye.z).powi(2)).sqrt();
            // Quest 3 has about 25 display pixels per degree. Avoid blurring
            // nearby text and add hysteresis as the viewer crosses the threshold.
            let density = w as f32 * distance / (p.size.x * 1432.);
            image.filtered = density > if image.filtered { 1.9 } else { 2.2 };
        }
        Ok(true)
    }
    pub(crate) fn quads<'a>(
        &'a self,
        space: &'a xr::Space,
        pages: &[PageLayer],
    ) -> Vec<xr::CompositionLayerQuad<'a, Api>> {
        pages
            .iter()
            .zip(&self.images)
            .map(|(page, image)| {
                let p = page.panel;
                let t = p.pose.position;
                let q = p.pose.rotation.normalize();
                let [width, height] = image.size;
                let quad = xr::CompositionLayerQuad::new()
                    .space(space)
                    .eye_visibility(xr::EyeVisibility::BOTH)
                    .layer_flags(
                        xr::CompositionLayerFlags::BLEND_TEXTURE_SOURCE_ALPHA
                            | xr::CompositionLayerFlags::UNPREMULTIPLIED_ALPHA,
                    )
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
                if let Some(extra) = self.settings.as_ref().filter(|_| image.filtered) {
                    let mut raw = quad.into_raw();
                    raw.next = std::ptr::from_ref(extra).cast();
                    // SAFETY: settings, space and swapchain outlive this submission.
                    unsafe { xr::CompositionLayerQuad::from_raw(raw) }
                } else {
                    quad
                }
            })
            .collect()
    }
}
