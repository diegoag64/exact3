//! Two eye layers with tile-local MSAA. The runtime receives ordinary
//! single-sample textures. Switching framebuffer resolves both layers.
use crate::{xr, Game, Result};
use glow::{self as gl, HasContext};
type Attach = unsafe extern "C" fn(u32, u32, u32, i32, i32, i32, i32);

pub struct Surface<'a> {
    gl: &'a gl::Context,
    framebuffers: std::cell::RefCell<std::collections::HashMap<gl::Texture, gl::Framebuffer>>,
    samples: i32,
    depth: gl::Texture,
    attach: Attach,
    width: i32,
    height: i32,
}
impl<'a> Surface<'a> {
    pub fn new(gl: &'a gl::Context, width: i32, height: i32) -> Result<Self> {
        Self::with_samples(gl, width, height, 2)
    }
    pub fn with_samples(
        gl: &'a gl::Context,
        width: i32,
        height: i32,
        samples: i32,
    ) -> Result<Self> {
        if !matches!(samples, 2 | 4) {
            return Err("multiview requires two or four samples".into());
        }
        for name in [
            "GL_OVR_multiview2",
            "GL_OVR_multiview_multisampled_render_to_texture",
        ] {
            if !gl.supported_extensions().contains(name) {
                return Err(format!("{name} unavailable").into());
            }
        }
        // SAFETY: extension and entry point are checked on this EGL context.
        unsafe {
            #[cfg(windows)]
            let proc = crate::pcvr::wgl::address("glFramebufferTextureMultisampleMultiviewOVR");
            #[cfg(target_os = "android")]
            let proc = crate::android::eglGetProcAddress(
                c"glFramebufferTextureMultisampleMultiviewOVR".as_ptr(),
            );
            if proc.is_null() {
                return Err("no GLES multiview entry point".into());
            }
            let attach = std::mem::transmute::<*const std::ffi::c_void, Attach>(proc);

            crate::eyes::begin_gl_check(gl, "multiview depth allocation")?;
            let depth = gl.create_texture()?;
            gl.bind_texture(gl::TEXTURE_2D_ARRAY, Some(depth));
            gl.tex_storage_3d(
                gl::TEXTURE_2D_ARRAY,
                1,
                gl::DEPTH_COMPONENT24,
                width,
                height,
                2,
            );
            gl.bind_texture(gl::TEXTURE_2D_ARRAY, None);
            if gl.get_error() != gl::NO_ERROR {
                gl.delete_texture(depth);
                return Err("multiview depth allocation failed".into());
            }
            Ok(Self {
                gl,
                framebuffers: Default::default(),
                samples,
                depth,
                attach,
                width,
                height,
            })
        }
    }
    pub(crate) fn viewport(&self, scale: f32) -> xr::Rect2Di {
        viewport(self.width, self.height, scale)
    }
    pub(crate) fn bind(&self, gl: &gl::Context, color: gl::Texture) -> bool {
        // SAFETY: level zero of each array has two layers on the current context.
        unsafe {
            let mut cache = self.framebuffers.borrow_mut();
            if let Some(&fb) = cache.get(&color) {
                gl.bind_framebuffer(gl::FRAMEBUFFER, Some(fb));
                return true;
            }
            if crate::eyes::begin_gl_check(gl, "multiview attachment").is_err() {
                return false;
            }
            let Ok(fb) = gl.create_framebuffer() else {
                return false;
            };
            gl.bind_framebuffer(gl::FRAMEBUFFER, Some(fb));
            for (slot, t) in [
                (gl::COLOR_ATTACHMENT0, color),
                (gl::DEPTH_ATTACHMENT, self.depth),
            ] {
                (self.attach)(gl::FRAMEBUFFER, slot, t.0.get(), 0, self.samples, 0, 2);
            }
            let status = gl.check_framebuffer_status(gl::FRAMEBUFFER);
            let error = gl.get_error();
            if status != gl::FRAMEBUFFER_COMPLETE || error != gl::NO_ERROR {
                gl.delete_framebuffer(fb);
                return false;
            }
            cache.insert(color, fb);
            true
        }
    }
    /// Draw into the supplied two-layer colour texture and resolve it before returning.
    pub fn draw(
        &self,
        gl: &gl::Context,
        color: gl::Texture,
        game: &impl Game,
        eyes: &[xr::View; 2],
    ) -> Result<()> {
        self.draw_region(gl, color, game, eyes, self.viewport(1.))
    }
    pub(crate) fn draw_region(
        &self,
        gl: &gl::Context,
        color: gl::Texture,
        game: &impl Game,
        eyes: &[xr::View; 2],
        r: xr::Rect2Di,
    ) -> Result<()> {
        let result = if self.bind(gl, color) {
            // SAFETY: use the same centered subimage that the host submits for both eyes.
            unsafe {
                gl.viewport(r.offset.x, r.offset.y, r.extent.width, r.extent.height);
            }
            let result = game.draw_stereo(gl, eyes);
            // SAFETY: depth is transient. Colour must survive the resolve.
            unsafe {
                gl.invalidate_framebuffer(gl::FRAMEBUFFER, &[gl::DEPTH_ATTACHMENT]);
            }
            result
        } else {
            Err("incomplete multiview framebuffer".into())
        };
        // SAFETY: return to the default framebuffer in the owning context.
        unsafe {
            gl.bind_framebuffer(gl::FRAMEBUFFER, None);
        }
        result
    }
    pub fn destroy(self, _gl: &gl::Context) {
        drop(self)
    }
}
impl Drop for Surface<'_> {
    fn drop(&mut self) {
        // SAFETY: the host drops its targets while their context is current.
        unsafe {
            for fb in self.framebuffers.get_mut().values() {
                self.gl.delete_framebuffer(*fb);
            }
            self.gl.delete_texture(self.depth);
        }
    }
}

fn viewport(width: i32, height: i32, scale: f32) -> xr::Rect2Di {
    // Symmetric insets keep the optical center fixed even on foveated images.
    let scale = if scale.is_finite() {
        scale.clamp(0.5, 1.)
    } else {
        1.
    };
    let inset = |size: i32| ((size as f32 * (1. - scale) * 0.5) as i32 / 4) * 4;
    let x = inset(width);
    let y = inset(height);
    xr::Rect2Di {
        offset: xr::Offset2Di { x, y },
        extent: xr::Extent2Di {
            width: width - 2 * x,
            height: height - 2 * y,
        },
    }
}
#[cfg(test)]
mod tests {
    use super::viewport;

    #[test]
    fn viewport_stays_centered_and_recovers_full_resolution() {
        for scale in [-1., 0.6, 0.85, 1., 2., f32::NAN] {
            let r = viewport(2016, 2112, scale);
            assert_eq!(2 * r.offset.x + r.extent.width, 2016);
            assert_eq!(2 * r.offset.y + r.extent.height, 2112);
            assert!(r.extent.width >= 1008 && r.extent.height >= 1056);
            if !scale.is_finite() || scale >= 1. {
                assert_eq!((r.offset.x, r.offset.y), (0, 0));
            }
        }
    }
}
