use super::MobileAudioController;
use super::{glow, host, xr, Game, Result};
use exact_game_host::AudioPull;
pub use jni_sys as jni;
use std::ffi::{c_char, c_void, CString};
use std::ptr;
/// The standalone Android audio driver, polled once per rendered frame.
pub fn audio(pull: std::sync::Arc<dyn AudioPull>) -> MobileAudioController {
    MobileAudioController::new(pull, |p| {
        exact_game_android_surface_ffi::open_aaudio_stream(p, std::sync::Arc::new(|| {})).map(Some)
    })
}

#[link(name = "EGL")]
extern "C" {
    pub(crate) fn eglGetProcAddress(name: *const c_char) -> *const c_void;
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
    let available = entry.enumerate_extensions()?;
    extensions.fb_composition_layer_settings = available.fb_composition_layer_settings;
    extensions.meta_touch_controller_plus = available.meta_touch_controller_plus;
    extensions.ext_performance_settings = available.ext_performance_settings;
    extensions.ext_local_floor = available.ext_local_floor;
    extensions.fb_display_refresh_rate = available.fb_display_refresh_rate;
    if available.fb_swapchain_update_state
        && available.fb_foveation
        && available.fb_foveation_configuration
    {
        extensions.fb_swapchain_update_state = true;
        extensions.fb_foveation = true;
        extensions.fb_foveation_configuration = true;
        extensions.fb_swapchain_update_state_opengl_es =
            available.fb_swapchain_update_state_opengl_es;
    }

    let instance = entry.create_instance(&host::application(), &extensions, &[], &platform)?;
    let system = instance.system(xr::FormFactor::HEAD_MOUNTED_DISPLAY)?;
    instance.graphics_requirements::<xr::OpenGlEs>(system)?;
    let (session, waiter, stream) = instance.create_session::<xr::OpenGlEs>(
        system,
        &xr::opengles::SessionCreateInfo::Android {
            display: display as _,
            config: config as _,
            context: context as _,
        },
    )?;
    let gl = glow::Context::from_loader_function(|s| {
        eglGetProcAddress(CString::new(s).unwrap().as_ptr())
    });

    let field = api.GetFieldID.unwrap()(env, class, c"recordingFd".as_ptr(), c"I".as_ptr());
    if field.is_null() {
        return Err("missing session recorder field".into());
    }
    let fd = api.GetIntField.unwrap()(env, activity, field);
    let recording = if fd >= 0 {
        // SAFETY: the activity holds its ParcelFileDescriptor open across run.
        Some(std::fs::File::from(
            std::os::fd::BorrowedFd::borrow_raw(fd).try_clone_to_owned()?,
        ))
    } else {
        None
    };
    host::render::<G>(
        &gl,
        &instance,
        system,
        (session, waiter, stream),
        extensions
            .meta_touch_controller_plus
            .then_some("/interaction_profiles/meta/touch_controller_plus"),
        recording,
        || api.GetBooleanField.unwrap()(env, activity, stopped) != 0,
    )
}

pub(crate) fn configure(session: &xr::Session<xr::OpenGlEs>, preferred: u32) {
    let exts = session.instance().exts();
    if let Some(perf) = &exts.ext_performance_settings {
        // SAFETY: the extension is enabled on this running session's instance.
        let result = unsafe {
            (perf.perf_settings_set_performance_level)(
                session.as_raw(),
                xr::sys::PerfSettingsDomainEXT::CPU,
                xr::sys::PerfSettingsLevelEXT::SUSTAINED_HIGH,
            )
        };
        log(false, &format!("CPU sustained high {result:?}"));
    }
    if exts.fb_display_refresh_rate.is_some() {
        match session.enumerate_display_refresh_rates() {
            Ok(rates) => {
                log(false, &format!("refresh options {rates:?} Hz"));
                for hz in [Some(preferred), (preferred != 72).then_some(72)]
                    .into_iter()
                    .flatten()
                {
                    if let Some(&rate) = rates.iter().find(|&&rate| (rate - hz as f32).abs() < 0.1)
                    {
                        let result = session.request_display_refresh_rate(rate);
                        log(false, &format!("request {rate} Hz {result:?}"));
                        if result.is_ok() {
                            return;
                        }
                    }
                }
            }
            Err(e) => log(true, &format!("cannot enumerate refresh rates: {e}")),
        }
    }
    log(false, "using runtime refresh rate");
}

pub(crate) fn foveated(
    session: &xr::Session<xr::OpenGlEs>,
    format: u32,
    width: u32,
    height: u32,
) -> Result<xr::Swapchain<xr::OpenGlEs>> {
    use xr::sys::{self, Handle};
    let ext = session
        .instance()
        .exts()
        .fb_swapchain_update_state
        .as_ref()
        .ok_or("no swapchain update extension")?;
    let profile = session.create_foveation_profile(Some(xr::FoveationLevelProfile {
        level: xr::FoveationLevelFB::HIGH,
        vertical_offset: 0.,
        dynamic: xr::FoveationDynamicFB::LEVEL_ENABLED,
    }))?;
    // The safe swapchain constructor has no next chain. GLES uses scaled bins.
    let foveation = sys::SwapchainCreateInfoFoveationFB {
        ty: sys::SwapchainCreateInfoFoveationFB::TYPE,
        next: ptr::null_mut(),
        flags: sys::SwapchainCreateFoveationFlagsFB::SCALED_BIN,
    };
    let info = sys::SwapchainCreateInfo {
        ty: sys::SwapchainCreateInfo::TYPE,
        next: ptr::from_ref(&foveation).cast(),
        create_flags: xr::SwapchainCreateFlags::EMPTY,
        usage_flags: xr::SwapchainUsageFlags::COLOR_ATTACHMENT | xr::SwapchainUsageFlags::SAMPLED,
        format: format.into(),
        sample_count: 1,
        width,
        height,
        face_count: 1,
        array_size: 2,
        mip_count: 1,
    };
    let mut raw = sys::Swapchain::NULL;
    // SAFETY: info and its next chain are live. Transfer ownership exactly once
    // on success, including on an error from the subsequent state update.
    unsafe {
        let result = (session.instance().fp().create_swapchain)(session.as_raw(), &info, &mut raw);
        if result != sys::Result::SUCCESS {
            return Err(result.into());
        }
        let chain = xr::Swapchain::from_raw(session.clone(), raw);
        let state = sys::SwapchainStateFoveationFB {
            ty: sys::SwapchainStateFoveationFB::TYPE,
            next: ptr::null_mut(),
            flags: sys::SwapchainStateFoveationFlagsFB::EMPTY,
            profile: profile.as_raw(),
        };
        let result = (ext.update_swapchain)(raw, ptr::from_ref(&state).cast());
        if result != sys::Result::SUCCESS {
            return Err(result.into());
        }
        Ok(chain)
    }
}
