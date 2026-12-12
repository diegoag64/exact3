//! Per-eye fallback and desktop multisample resolve. Each runtime image gets
//! its own validated framebuffer on first acquisition.
use crate::Result;
use glow::{self as gl, HasContext};
use std::cell::RefCell;
use std::collections::HashMap;
pub(crate) struct Eye<'a> {
    gl: &'a gl::Context,
    width: i32,
    height: i32,
    depth: gl::Renderbuffer,
    msaa: Option<(gl::Framebuffer, gl::Renderbuffer)>,
    images: RefCell<HashMap<gl::Texture, gl::Framebuffer>>,
}
impl<'a> Eye<'a> {
    pub(crate) fn new(
        gl: &'a gl::Context,
        width: i32,
        height: i32,
        format: u32,
        samples: i32,
    ) -> Result<Self> {
        begin_gl_check(gl, "eye allocation")?;
        // SAFETY: renderbuffers and framebuffers are local to this context.
        unsafe {
            let depth = gl.create_renderbuffer()?;
            let mut eye = Self {
                gl,
                width,
                height,
                depth,
                msaa: None,
                images: RefCell::default(),
            };
            gl.bind_renderbuffer(gl::RENDERBUFFER, Some(depth));
            if samples > 1 {
                let fb = gl.create_framebuffer()?;
                let color = match gl.create_renderbuffer() {
                    Ok(c) => c,
                    Err(e) => {
                        gl.delete_framebuffer(fb);
                        return Err(e.into());
                    }
                };
                eye.msaa = Some((fb, color));
                gl.renderbuffer_storage_multisample(
                    gl::RENDERBUFFER,
                    samples,
                    gl::DEPTH_COMPONENT24,
                    width,
                    height,
                );
                gl.bind_renderbuffer(gl::RENDERBUFFER, Some(color));
                gl.renderbuffer_storage_multisample(
                    gl::RENDERBUFFER,
                    samples,
                    format,
                    width,
                    height,
                );
                gl.bind_framebuffer(gl::FRAMEBUFFER, Some(fb));
                for (attachment, buffer) in [
                    (gl::COLOR_ATTACHMENT0, color),
                    (gl::DEPTH_ATTACHMENT, depth),
                ] {
                    gl.framebuffer_renderbuffer(
                        gl::FRAMEBUFFER,
                        attachment,
                        gl::RENDERBUFFER,
                        Some(buffer),
                    );
                }
                let status = gl.check_framebuffer_status(gl::FRAMEBUFFER);
                gl.bind_framebuffer(gl::FRAMEBUFFER, None);
                if gl.get_error() != gl::NO_ERROR || status != gl::FRAMEBUFFER_COMPLETE {
                    return Err("unsupported eye MSAA".into());
                }
            } else {
                gl.renderbuffer_storage(gl::RENDERBUFFER, gl::DEPTH_COMPONENT24, width, height);
            }
            Ok(eye)
        }
    }
    pub(crate) fn draw(
        &self,
        color: gl::Texture,
        render: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let gl = self.gl;
        // SAFETY: the caller has acquired and waited for this image.
        unsafe {
            let mut images = self.images.borrow_mut();
            let dst = match images.entry(color) {
                std::collections::hash_map::Entry::Occupied(e) => *e.get(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    begin_gl_check(gl, "eye attachment")?;
                    let fb = gl.create_framebuffer()?;
                    gl.bind_framebuffer(gl::FRAMEBUFFER, Some(fb));
                    gl.framebuffer_texture_2d(
                        gl::FRAMEBUFFER,
                        gl::COLOR_ATTACHMENT0,
                        gl::TEXTURE_2D,
                        Some(color),
                        0,
                    );
                    if self.msaa.is_none() {
                        gl.framebuffer_renderbuffer(
                            gl::FRAMEBUFFER,
                            gl::DEPTH_ATTACHMENT,
                            gl::RENDERBUFFER,
                            Some(self.depth),
                        );
                    }
                    let status = gl.check_framebuffer_status(gl::FRAMEBUFFER);
                    if status != gl::FRAMEBUFFER_COMPLETE || gl.get_error() != gl::NO_ERROR {
                        gl.delete_framebuffer(fb);
                        return Err("incomplete eye target".into());
                    }
                    *e.insert(fb)
                }
            };
            gl.bind_framebuffer(gl::FRAMEBUFFER, Some(self.msaa.map_or(dst, |p| p.0)));
            gl.viewport(0, 0, self.width, self.height);
            let result = render();
            gl.invalidate_framebuffer(gl::FRAMEBUFFER, &[gl::DEPTH_ATTACHMENT]);
            if self.msaa.is_some() && result.is_ok() {
                gl.bind_framebuffer(gl::DRAW_FRAMEBUFFER, Some(dst));
                gl.blit_framebuffer(
                    0,
                    0,
                    self.width,
                    self.height,
                    0,
                    0,
                    self.width,
                    self.height,
                    gl::COLOR_BUFFER_BIT,
                    gl::NEAREST,
                );
            }
            gl.bind_framebuffer(gl::FRAMEBUFFER, None);
            result
        }
    }
}
impl Drop for Eye<'_> {
    fn drop(&mut self) {
        // SAFETY: the host drops targets before releasing the context.
        unsafe {
            for fb in self.images.get_mut().values() {
                self.gl.delete_framebuffer(*fb);
            }
            if let Some((fb, rb)) = self.msaa {
                self.gl.delete_framebuffer(fb);
                self.gl.delete_renderbuffer(rb);
            }
            self.gl.delete_renderbuffer(self.depth);
        }
    }
}

// GL errors belong to the context. Separate earlier game calls from a fresh
// validation without hiding allocation failures or spinning on a lost context.
pub(crate) fn begin_gl_check(gl: &gl::Context, operation: &str) -> Result<()> {
    for _ in 0..16 {
        // SAFETY: the host owns the current context on this thread.
        let error = unsafe { gl.get_error() };
        if error == gl::NO_ERROR {
            return Ok(());
        }
        crate::log(true, &format!("GL error before {operation}: {error:#x}"));
        if error == gl::OUT_OF_MEMORY || error == gl::CONTEXT_LOST {
            return Err(format!("GL context unusable before {operation}: {error:#x}").into());
        }
    }
    Err(format!("persistent GL errors before {operation}").into())
}
