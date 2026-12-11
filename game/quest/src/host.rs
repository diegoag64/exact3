use super::controls;
pub use exact_game_android::MobileAudioController;
pub use exact_game_host::{AudioPull, Refusal};
use exact_game_xr::XrInput;
pub use glow;
use glow::HasContext;
pub use jni_sys as jni;
pub use openxr as xr;
use std::ffi::{c_char, c_void, CString};
use std::ptr;
use xr::{OpenGlEs as Es, SessionState as State};

/// The standalone Android audio driver, polled once per rendered frame.
pub fn audio(pull: std::sync::Arc<dyn AudioPull>) -> MobileAudioController {
    MobileAudioController::new(pull, |p| {
        exact_game_android_surface_ffi::open_aaudio_stream(p, std::sync::Arc::new(|| {})).map(Some)
    })
}

#[link(name = "EGL")]
extern "C" {
    fn eglGetProcAddress(name: *const c_char) -> *const c_void;
}
#[link(name = "log")]
extern "C" {
    fn __android_log_write(priority: i32, tag: *const c_char, msg: *const c_char) -> i32;
}
pub fn log(error: bool, text: &str) {
    if let Ok(s) = CString::new(text) {
        // SAFETY: both strings live for the call.
        unsafe {
            __android_log_write(if error { 6 } else { 4 }, c"exact-xr".as_ptr(), s.as_ptr());
        }
    }
}
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub trait Game: Sized {
    fn new(gl: &glow::Context) -> Result<Self>;
    fn focused(&mut self, _active: bool) {}
    /// Called once before drawing either view. Time is predicted display time in nanoseconds.
    fn update(
        &mut self,
        gl: &glow::Context,
        time: i64,
        input: XrInput,
        vibrate: &mut dyn FnMut(&str),
    ) -> Result<()>;
    /// The host has bound a colour and depth target and set its viewport.
    fn draw(&self, gl: &glow::Context, eye: &xr::View) -> Result<()>;
}

struct Target {
    chain: xr::Swapchain<Es>,
    images: Vec<u32>,
    rect: xr::Rect2Di,
    framebuffer: glow::Framebuffer,
    depth: glow::Renderbuffer,
}
impl Target {
    fn new(
        gl: &glow::Context,
        session: &xr::Session<Es>,
        v: xr::ViewConfigurationView,
        format: u32,
    ) -> Result<Self> {
        let width = v.recommended_image_rect_width;
        let height = v.recommended_image_rect_height;
        let chain = session.create_swapchain(&xr::SwapchainCreateInfo {
            create_flags: xr::SwapchainCreateFlags::EMPTY,
            usage_flags: xr::SwapchainUsageFlags::COLOR_ATTACHMENT,
            format,
            sample_count: 1,
            width,
            height,
            face_count: 1,
            array_size: 1,
            mip_count: 1,
        })?;
        let images = chain.enumerate_images()?;
        let rect = xr::Rect2Di {
            offset: xr::Offset2Di { x: 0, y: 0 },
            extent: xr::Extent2Di {
                width: width as i32,
                height: height as i32,
            },
        };
        // SAFETY: this thread owns the current context and both new attachments.
        unsafe {
            let framebuffer = gl.create_framebuffer()?;
            let depth = gl.create_renderbuffer()?;
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(depth));
            gl.renderbuffer_storage(
                glow::RENDERBUFFER,
                glow::DEPTH_COMPONENT24,
                width as i32,
                height as i32,
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            gl.framebuffer_renderbuffer(
                glow::FRAMEBUFFER,
                glow::DEPTH_ATTACHMENT,
                glow::RENDERBUFFER,
                Some(depth),
            );
            Ok(Self {
                chain,
                images,
                rect,
                framebuffer,
                depth,
            })
        }
    }
    fn render(&mut self, gl: &glow::Context, game: &impl Game, eye: &xr::View) -> Result<()> {
        let index = self.chain.acquire_image()?;
        self.chain.wait_image(xr::Duration::INFINITE)?;
        // SAFETY: the acquired texture belongs to this context until release.
        let result = unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.framebuffer));
            let image =
                std::num::NonZeroU32::new(self.images[index as usize]).map(glow::NativeTexture);
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                image,
                0,
            );
            gl.viewport(0, 0, self.rect.extent.width, self.rect.extent.height);
            let result =
                if gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE {
                    game.draw(gl, eye)
                } else {
                    Err("incomplete eye framebuffer".into())
                };
            gl.invalidate_framebuffer(glow::FRAMEBUFFER, &[glow::DEPTH_ATTACHMENT]);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.flush();
            result
        };
        self.chain.release_image()?;
        result
    }
}

/// Entry point called synchronously on the activity's rendering thread.
///
/// # Safety
/// The JNI environment, activity reference, and current EGL display, configuration
/// and context must all remain valid on this thread for the duration of the call.
pub unsafe fn run<G: Game>(
    env: *mut jni::JNIEnv,
    activity: jni::jobject,
    display: i64,
    config: i64,
    context: i64,
) -> Result<()> {
    let api = &**env;
    let mut vm = ptr::null_mut();
    if api.GetJavaVM.unwrap()(env, &mut vm) != 0 {
        return Err("Java VM unavailable".into());
    }
    let class = api.GetObjectClass.unwrap()(env, activity);
    let stopped = api.GetFieldID.unwrap()(env, class, c"destroyed".as_ptr(), c"Z".as_ptr());
    if stopped.is_null() {
        return Err("activity lifecycle unavailable".into());
    }
    // The loader may hand the activity to other threads. Keep a global
    // reference until all runtime objects and the loader have been dropped.
    struct Global(*mut jni::JNIEnv, jni::jobject);
    impl Drop for Global {
        fn drop(&mut self) {
            // SAFETY: dropped on this same attached thread before returning to Java.
            unsafe { (**self.0).DeleteGlobalRef.unwrap()(self.0, self.1) }
        }
    }
    let reference = api.NewGlobalRef.unwrap()(env, activity);
    if reference.is_null() {
        return Err("could not retain activity".into());
    }
    let global = Global(env, reference);
    let platform = xr::AndroidPlatformInfo::new(vm.cast(), global.1.cast());
    let entry = xr::Entry::load(&platform)?;
    let mut extensions = xr::ExtensionSet::default();
    extensions.khr_opengl_es_enable = true;
    extensions.khr_android_create_instance = true;
    extensions.meta_touch_controller_plus =
        entry.enumerate_extensions()?.meta_touch_controller_plus;
    let instance = entry.create_instance(
        &xr::ApplicationInfo {
            application_name: "Exact Game",
            application_version: 1,
            engine_name: "Exact",
            engine_version: 3,
            api_version: xr::Version::new(1, 0, 34),
        },
        &extensions,
        &[],
        &platform,
    )?;
    let system = instance.system(xr::FormFactor::HEAD_MOUNTED_DISPLAY)?;
    instance.graphics_requirements::<Es>(system)?;
    let (session, mut waiter, mut stream) = instance.create_session::<Es>(
        system,
        &xr::opengles::SessionCreateInfo::Android {
            display: display as _,
            config: config as _,
            context: context as _,
        },
    )?;
    let mut controls = controls::Controls::new(
        &instance,
        &session,
        extensions
            .meta_touch_controller_plus
            .then_some("/interaction_profiles/meta/touch_controller_plus"),
    )?;
    let space = session
        .create_reference_space(xr::ReferenceSpaceType::STAGE, xr::Posef::IDENTITY)
        .or_else(|_| {
            session.create_reference_space(xr::ReferenceSpaceType::LOCAL, xr::Posef::IDENTITY)
        })?;
    let gl = glow::Context::from_loader_function(|s| {
        eglGetProcAddress(CString::new(s).unwrap().as_ptr())
    });
    let stereo = xr::ViewConfigurationType::PRIMARY_STEREO;
    let formats = session.enumerate_swapchain_formats()?;
    let format = [glow::SRGB8_ALPHA8, glow::RGBA8]
        .into_iter()
        .find(|f| formats.contains(f))
        .ok_or("no RGBA swapchain")?;
    let mut targets = instance
        .enumerate_view_configuration_views(system, stereo)?
        .into_iter()
        .map(|v| Target::new(&gl, &session, v, format))
        .collect::<Result<Vec<_>>>()?;
    if targets.len() != 2 {
        return Err("stereo needs two eyes".into());
    }
    let mut game = G::new(&gl)?;
    let mut buffer = xr::EventDataBuffer::new();
    let mut running = false;
    let mut frames = 0u64;
    'session: loop {
        while let Some(event) = instance.poll_event(&mut buffer)? {
            match event {
                xr::Event::SessionStateChanged(e) => {
                    log(false, &format!("session {:?}", e.state()));
                    game.focused(e.state() == State::FOCUSED);
                    match e.state() {
                        State::READY => {
                            session.begin(stereo)?;
                            running = true;
                        }
                        State::STOPPING => {
                            session.end()?;
                            running = false;
                        }
                        State::EXITING | State::LOSS_PENDING => break 'session,
                        _ => {}
                    }
                }
                xr::Event::InstanceLossPending(_) => break 'session,
                xr::Event::ReferenceSpaceChangePending(_) => controls.recentered(),
                xr::Event::InteractionProfileChanged(_) => {
                    controls.profile_changed(&instance, &session)
                }
                _ => {}
            }
        }
        if api.GetBooleanField.unwrap()(env, activity, stopped) != 0 {
            if running {
                let _ = session.request_exit();
            }
            break;
        }
        if !running {
            std::thread::sleep(std::time::Duration::from_millis(10));
            continue;
        }
        let frame = waiter.wait()?;
        let time = frame.predicted_display_time;
        stream.begin()?;
        let blend = xr::EnvironmentBlendMode::OPAQUE;
        if !frame.should_render {
            stream.end(time, blend, &[])?;
            continue;
        }
        let (flags, eyes) = session.locate_views(stereo, time, &space)?;
        if !flags
            .contains(xr::ViewStateFlags::ORIENTATION_VALID | xr::ViewStateFlags::POSITION_VALID)
            || eyes.len() != 2
        {
            stream.end(time, blend, &[])?;
            continue;
        }
        let input = controls.frame(&session, &space, time);
        game.update(&gl, time.as_nanos(), input, &mut |request| {
            controls.vibrate(&session, request)
        })?;
        for (target, eye) in targets.iter_mut().zip(&eyes) {
            target.render(&gl, &game, eye)?;
        }
        let views: Vec<_> = targets
            .iter()
            .zip(&eyes)
            .map(|(target, eye)| {
                xr::CompositionLayerProjectionView::new()
                    .pose(eye.pose)
                    .fov(eye.fov)
                    .sub_image(
                        xr::SwapchainSubImage::new()
                            .swapchain(&target.chain)
                            .image_rect(target.rect),
                    )
            })
            .collect();
        stream.end(
            time,
            blend,
            &[&xr::CompositionLayerProjection::new()
                .space(&space)
                .views(&views)],
        )?;
        frames += 1;
        if frames == 1 || frames % 720 == 0 {
            log(
                false,
                &format!(
                    "submitted stereo frame {frames}, GL error {:#x}",
                    gl.get_error()
                ),
            );
        }
    }
    for target in targets {
        gl.delete_framebuffer(target.framebuffer);
        gl.delete_renderbuffer(target.depth);
    }
    Ok(())
}
