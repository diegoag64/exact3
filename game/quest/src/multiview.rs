//! Two eye layers with tile-local 2x MSAA. The runtime receives ordinary
//! single-sample textures. Switching framebuffer resolves both layers.
use crate::{android::eglGetProcAddress, xr, Game, Result};
use glow::{self as gl, HasContext};
type Attach = unsafe extern "C" fn(u32, u32, u32, i32, i32, i32, i32);

pub struct Surface {
    framebuffer: gl::Framebuffer,
    depth: gl::Texture,
    attach: Attach,
    width: i32,
    height: i32,
}
impl Surface {
    pub fn new(gl: &gl::Context, width: i32, height: i32) -> Result<Self> {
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
            let proc = eglGetProcAddress(c"glFramebufferTextureMultisampleMultiviewOVR".as_ptr());
            if proc.is_null() {
                return Err("no GLES multiview entry point".into());
            }
            let attach = std::mem::transmute::<*const std::ffi::c_void, Attach>(proc);
            let framebuffer = gl.create_framebuffer()?;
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
            Ok(Self {
                framebuffer,
                depth,
                attach,
                width,
                height,
            })
        }
    }
    pub(crate) fn bind(&self, gl: &gl::Context, color: gl::Texture) -> bool {
        // SAFETY: level zero of each array has two layers on the current context.
        unsafe {
            gl.bind_framebuffer(gl::FRAMEBUFFER, Some(self.framebuffer));
            for (slot, t) in [
                (gl::COLOR_ATTACHMENT0, color),
                (gl::DEPTH_ATTACHMENT, self.depth),
            ] {
                (self.attach)(gl::FRAMEBUFFER, slot, t.0.get(), 0, 2, 0, 2);
            }
            let status = gl.check_framebuffer_status(gl::FRAMEBUFFER);
            let error = gl.get_error();
            gl.viewport(0, 0, self.width, self.height);
            status == gl::FRAMEBUFFER_COMPLETE && error == gl::NO_ERROR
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
        let result = if self.bind(gl, color) {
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
    pub fn destroy(self, gl: &gl::Context) {
        // SAFETY: both objects belong to this surface.
        unsafe {
            gl.delete_framebuffer(self.framebuffer);
            gl.delete_texture(self.depth);
        }
    }
}
