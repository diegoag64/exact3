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

    host::render::<G>(
        &gl,
        &instance,
        system,
        (session, waiter, stream),
        extensions
            .meta_touch_controller_plus
            .then_some("/interaction_profiles/meta/touch_controller_plus"),
        || api.GetBooleanField.unwrap()(env, activity, stopped) != 0,
    )
}
