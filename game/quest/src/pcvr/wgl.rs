//! A private WGL context. Only the desktop simulator shows its window.
use crate::{
    glow::{self, HasContext},
    xr, Result,
};
use std::{
    ffi::{c_void, CString},
    ptr::{null, null_mut},
};
use windows_sys::core::w;
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::{
        Gdi::{GetDC, ReleaseDC, HDC},
        OpenGL::*,
    },
    System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
    UI::WindowsAndMessaging::*,
};

pub(super) struct Context {
    pub(super) window: HWND,
    dc: HDC,
    rc: HGLRC,
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: the context and its handles stay on the creating thread. A failed
        // constructor leaves any handles it did not acquire null.
        unsafe {
            if !self.rc.is_null() {
                if wglGetCurrentContext() == self.rc {
                    wglMakeCurrent(null_mut(), null_mut());
                }
                wglDeleteContext(self.rc);
            }
            if !self.dc.is_null() {
                ReleaseDC(self.window, self.dc);
            }
            if !self.window.is_null() {
                DestroyWindow(self.window);
            }
        }
    }
}

pub(crate) fn address(name: &str) -> *const c_void {
    let name = CString::new(name).unwrap();
    let name = name.as_ptr().cast();
    // SAFETY: called only with a current WGL context. OpenGL 1.1 entry
    // points are exported directly by opengl32 instead of the driver.
    unsafe {
        if let Some(p) = wglGetProcAddress(name) {
            if !matches!(p as usize, 0..=3 | usize::MAX) {
                return p as *const c_void;
            }
        }
        GetProcAddress(GetModuleHandleW(w!("opengl32.dll")), name)
            .map_or(null(), |p| p as *const c_void)
    }
}

impl Context {
    pub(super) fn open(version: xr::Version) -> Result<(Self, glow::Context)> {
        Self::create(version, false)
    }
    pub(super) fn create(version: xr::Version, visible: bool) -> Result<(Self, glow::Context)> {
        // SAFETY: the calling thread owns the window and both GL contexts.
        // The temporary context is current only while loading the WGL extension.
        unsafe {
            if !wglGetCurrentContext().is_null() {
                return Err("PC VR needs a thread without a current WGL context".into());
            }
            let mut owner = Self {
                window: CreateWindowExW(
                    0,
                    w!("STATIC"),
                    w!("Exact OpenXR"),
                    if visible {
                        WS_OVERLAPPEDWINDOW
                    } else {
                        WS_POPUP
                    },
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    if visible { 1216 } else { 16 },
                    if visible { 840 } else { 16 },
                    null_mut(),
                    null_mut(),
                    GetModuleHandleW(null()),
                    null(),
                ),
                dc: null_mut(),
                rc: null_mut(),
            };
            if owner.window.is_null() {
                return Err(std::io::Error::last_os_error().into());
            }
            owner.dc = GetDC(owner.window);
            if owner.dc.is_null() {
                return Err("GetDC failed for the PC VR window".into());
            }
            let pixel = PIXELFORMATDESCRIPTOR {
                nSize: std::mem::size_of::<PIXELFORMATDESCRIPTOR>() as u16,
                nVersion: 1,
                dwFlags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER,
                iPixelType: PFD_TYPE_RGBA,
                cColorBits: 32,
                cAlphaBits: 8,
                cDepthBits: 24,
                ..Default::default()
            };
            let index = ChoosePixelFormat(owner.dc, &pixel);
            if index == 0 || SetPixelFormat(owner.dc, index, &pixel) == 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            owner.rc = wglCreateContext(owner.dc);
            if owner.rc.is_null() || wglMakeCurrent(owner.dc, owner.rc) == 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            let ptr = address("wglCreateContextAttribsARB");
            if ptr.is_null() {
                return Err("No hardware OpenGL driver with WGL_ARB_create_context".into());
            }
            type Create = unsafe extern "system" fn(HDC, HGLRC, *const i32) -> HGLRC;
            let create: Create = std::mem::transmute(ptr);
            // WGL_CONTEXT_MAJOR_VERSION_ARB, MINOR_VERSION_ARB and PROFILE_MASK_ARB (core).
            let attrs = [
                0x2091,
                version.major() as i32,
                0x2092,
                version.minor() as i32,
                0x9126,
                1,
                0,
            ];
            let core = create(owner.dc, null_mut(), attrs.as_ptr());
            if core.is_null() {
                return Err(format!(
                    "Cannot create OpenGL {version} core context: {}",
                    std::io::Error::last_os_error()
                )
                .into());
            }
            if wglMakeCurrent(owner.dc, core) == 0 {
                let e = std::io::Error::last_os_error();
                wglDeleteContext(core);
                return Err(e.into());
            }
            wglDeleteContext(owner.rc);
            owner.rc = core;
            let gl = glow::Context::from_loader_function(address);
            eprintln!(
                "[exact-xr] {} on {}",
                gl.get_parameter_string(glow::VERSION),
                gl.get_parameter_string(glow::RENDERER)
            );
            gl.enable(glow::FRAMEBUFFER_SRGB);
            Ok((owner, gl))
        }
    }

    pub(super) fn present(&self) -> Result<()> {
        // SAFETY: the window DC stays current throughout this frame.
        if unsafe { SwapBuffers(self.dc) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    }
    pub(super) fn binding(&self) -> xr::opengl::SessionCreateInfo {
        xr::opengl::SessionCreateInfo::Windows {
            h_dc: self.dc as isize,
            h_glrc: self.rc as isize,
        }
    }

    pub(super) fn closed(&self) -> bool {
        // SAFETY: only service messages for our own window on this thread.
        unsafe {
            let mut msg = MSG::default();
            if PeekMessageW(&mut msg, std::ptr::null_mut(), WM_QUIT, WM_QUIT, PM_REMOVE) != 0 {
                return true;
            }
            while PeekMessageW(&mut msg, self.window, 0, 0, PM_REMOVE) != 0 {
                if matches!(msg.message, WM_QUIT | WM_CLOSE) {
                    return true;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            false
        }
    }
}
