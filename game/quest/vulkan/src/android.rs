//! Android loader and activity lifetime for a standalone Vulkan session.
use super::{xr, Capabilities, Headset, ProjectionOptions};
pub use jni_sys as jni;
use std::ffi::{c_char, CString};

#[link(name = "log")]
extern "C" {
    fn __android_log_write(priority: i32, tag: *const c_char, message: *const c_char) -> i32;
}

pub fn log(error: bool, message: &str) {
    if let Ok(text) = CString::new(message) {
        // SAFETY: Both C strings live through the call.
        unsafe {
            __android_log_write(
                if error { 6 } else { 4 },
                c"exact-xr".as_ptr(),
                text.as_ptr(),
            );
        }
    }
}

// Last field of Headset. The loader may use the activity from other threads.
// Retain it even if a failed GPU drain quarantines the whole session.
pub(super) struct Activity {
    env: *mut jni::JNIEnv,
    object: jni::jobject,
    destroyed: jni::jfieldID,
    quarantined: jni::jfieldID,
    #[cfg(feature = "optimized")]
    cache: Option<std::path::PathBuf>,
    recording: Option<std::fs::File>,
}

impl Headset {
    /// Take the one-shot, private development recording armed before launch.
    /// Unarmed and older activities return None.
    pub fn take_recording(&mut self) -> Option<std::fs::File> {
        self.gpu.lifecycle.activity.as_mut()?.recording.take()
    }
}

impl Activity {
    #[cfg(feature = "optimized")]
    pub(super) fn load_cache(&self) -> Option<Vec<u8>> {
        let file = std::fs::File::open(self.cache.as_ref()?).ok()?;
        exact_gpu_vulkan::read_saved_pipeline_cache(&file)
            .map_err(|e| log(false, &e))
            .ok()
    }

    #[cfg(feature = "optimized")]
    pub(super) fn save_cache(&self, gpu: &exact_gpu_vulkan::VulkanDevice) {
        let Some(path) = &self.cache else { return };
        let report = gpu.pipeline_cache();
        log(false, &format!("Vulkan pipeline cache {report:?}"));
        if report.created == 0 || report.warm() {
            return;
        }
        let bytes = match gpu.save_pipeline_cache() {
            Ok(bytes) => bytes,
            Err(error) => return log(false, &error),
        };
        // QuestActivity serializes render sessions. A killed process can
        // leave a temporary file but never a partially replaced cache.
        let pending = path.with_extension("tmp");
        if let Err(error) =
            std::fs::write(&pending, &bytes).and_then(|_| std::fs::rename(&pending, path))
        {
            log(false, &format!("Vulkan cache write skipped: {error}"));
        } else {
            log(false, &format!("Vulkan cache saved {} bytes", bytes.len()));
        }
    }

    pub(super) fn quarantine(&self) {
        // SAFETY: The Java session lock is held and this thread owns the live activity.
        unsafe { (**self.env).SetBooleanField.unwrap()(self.env, self.object, self.quarantined, 1) }
    }

    pub(super) fn stopped(&self) -> bool {
        // SAFETY: The render thread owns both the JNI environment and activity.
        unsafe { (**self.env).GetBooleanField.unwrap()(self.env, self.object, self.destroyed) != 0 }
    }
}
impl Drop for Activity {
    fn drop(&mut self) {
        // SAFETY: The session has ended on the same attached Java thread.
        unsafe { (**self.env).DeleteGlobalRef.unwrap()(self.env, self.object) }
    }
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Load the Android runtime, create a Vulkan session and call the application
/// on the Java render thread. The bytes are the APK's baked shader manifest.
///
/// # Safety
/// Call synchronously from QuestActivity.run with its live JNI arguments.
/// The application must consume or drop the headset on this thread before
/// returning. Never retain it past this JNI invocation.
pub unsafe fn run(
    env: *mut jni::JNIEnv,
    activity: jni::jobject,
    shaders: jni::jbyteArray,
    requested: Capabilities,
    app: impl FnOnce(Headset, &[u8]) -> Result<()>,
) -> Result<()> {
    // SAFETY: Forward the same JNI arguments and callback contract.
    unsafe {
        run_with_mode(
            env,
            activity,
            shaders,
            requested,
            super::StereoMode::TwoPass,
            app,
        )
    }
}

/// Open the activity with a matching shader manifest and stereo mode.
///
/// # Safety
/// The calling thread and JNI lifetime requirements of [run] apply.
pub unsafe fn run_with_mode(
    env: *mut jni::JNIEnv,
    activity: jni::jobject,
    shaders: jni::jbyteArray,
    requested: Capabilities,
    mode: super::StereoMode,
    app: impl FnOnce(Headset, &[u8]) -> Result<()>,
) -> Result<()> {
    // SAFETY: Same JNI references and synchronous render thread.
    unsafe {
        start(
            env,
            activity,
            shaders,
            requested,
            mode,
            ProjectionOptions::default(),
            app,
        )
    }
}

/// Request a fixed medium profile for a direct multiview scene.
/// Call [Headset::run_direct] in the callback.
///
/// # Safety
/// The calling thread and JNI lifetime requirements of [run] apply.
pub unsafe fn run_foveated(
    env: *mut jni::JNIEnv,
    activity: jni::jobject,
    shaders: jni::jbyteArray,
    requested: Capabilities,
    app: impl FnOnce(Headset, &[u8]) -> Result<()>,
) -> Result<()> {
    // SAFETY: Same JNI references and synchronous render thread.
    unsafe {
        start(
            env,
            activity,
            shaders,
            requested,
            super::StereoMode::Multiview,
            ProjectionOptions {
                fixed_medium: true,
                ..Default::default()
            },
            app,
        )
    }
}

/// Open a direct stereo session with explicit projection requirements.
/// Call [Headset::run_direct] or [Headset::run_direct_with_layers].
///
/// # Safety
/// The calling thread and JNI lifetime requirements of [run] apply.
pub unsafe fn run_with_projection(
    env: *mut jni::JNIEnv,
    activity: jni::jobject,
    shaders: jni::jbyteArray,
    requested: Capabilities,
    projection: ProjectionOptions,
    app: impl FnOnce(Headset, &[u8]) -> Result<()>,
) -> Result<()> {
    // SAFETY: Same JNI references and synchronous render thread.
    unsafe {
        start(
            env,
            activity,
            shaders,
            requested,
            super::StereoMode::Multiview,
            projection,
            app,
        )
    }
}

unsafe fn start(
    env: *mut jni::JNIEnv,
    activity: jni::jobject,
    shaders: jni::jbyteArray,
    requested: Capabilities,
    mode: super::StereoMode,
    projection: ProjectionOptions,
    app: impl FnOnce(Headset, &[u8]) -> Result<()>,
) -> Result<()> {
    // SAFETY: The VM provides these references to this native call. Only
    // the global reference can cross the OpenXR loader boundary.
    let (owner, platform, manifest) = unsafe {
        let api = &**env;
        let mut vm = std::ptr::null_mut();
        if api.GetJavaVM.unwrap()(env, &mut vm) != 0 {
            return Err("Android VM unavailable".into());
        }
        let class = api.GetObjectClass.unwrap()(env, activity);
        if class.is_null() {
            return Err("missing Quest activity class".into());
        }
        let destroyed = api.GetFieldID.unwrap()(env, class, c"destroyed".as_ptr(), c"Z".as_ptr());
        if destroyed.is_null() {
            return Err("missing Quest activity lifecycle field".into());
        }
        let quarantined =
            api.GetFieldID.unwrap()(env, class, c"quarantined".as_ptr(), c"Z".as_ptr());
        if quarantined.is_null() {
            return Err("missing Vulkan activity teardown field".into());
        }
        // Only the packaged activity supplies this path, from getCacheDir().
        // Older launchers have no field and start without persistence.
        #[cfg(feature = "optimized")]
        let field = api.GetFieldID.unwrap()(env, class, c"cacheDir".as_ptr(), c"[B".as_ptr());
        #[cfg(feature = "optimized")]
        let cache = if field.is_null() {
            api.ExceptionClear.unwrap()(env);
            None
        } else {
            let path = api.GetObjectField.unwrap()(env, activity, field);
            if path.is_null() {
                None
            } else {
                let len = api.GetArrayLength.unwrap()(env, path);
                let mut bytes = vec![0u8; len as usize];
                api.GetByteArrayRegion.unwrap()(env, path, 0, len, bytes.as_mut_ptr().cast());
                if api.ExceptionCheck.unwrap()(env) != 0 {
                    return Err("reading private cache directory failed".into());
                }
                String::from_utf8(bytes)
                    .ok()
                    .map(std::path::PathBuf::from)
                    .filter(|dir| dir.is_absolute())
                    .map(|dir| dir.join("exact-pipelines.vk"))
            }
        };
        let field = api.GetFieldID.unwrap()(env, class, c"recordingFd".as_ptr(), c"I".as_ptr());
        let recording = if field.is_null() {
            api.ExceptionClear.unwrap()(env);
            None
        } else {
            let fd = api.GetIntField.unwrap()(env, activity, field);
            if fd < 0 {
                None
            } else {
                // SessionActivity owns the descriptor throughout this JNI call.
                let trace = std::os::fd::BorrowedFd::borrow_raw(fd);
                Some(std::fs::File::from(trace.try_clone_to_owned()?))
            }
        };
        let object = api.NewGlobalRef.unwrap()(env, activity);
        if object.is_null() {
            return Err("cannot retain Quest activity".into());
        }
        let owner = Activity {
            env,
            object,
            destroyed,
            quarantined,
            recording,
            #[cfg(feature = "optimized")]
            cache,
        };
        let mut bytes = Vec::new();
        if !shaders.is_null() {
            let len = api.GetArrayLength.unwrap()(env, shaders);
            bytes.resize(len as usize, 0u8);
            api.GetByteArrayRegion.unwrap()(env, shaders, 0, len, bytes.as_mut_ptr().cast());
            if api.ExceptionCheck.unwrap()(env) != 0 {
                return Err("reading shader manifest failed".into());
            }
        }
        (
            owner,
            xr::AndroidPlatformInfo::new(vm.cast(), object.cast()),
            bytes,
        )
    };
    // SAFETY: The VM and retained activity outlive entry, instance and session.
    let entry = unsafe { xr::Entry::load(&platform) }?;
    let available = entry.enumerate_extensions()?;
    if !available.khr_vulkan_enable2 || !available.khr_android_create_instance {
        return Err(
            "runtime requires XR_KHR_vulkan_enable2 and XR_KHR_android_create_instance".into(),
        );
    }
    let mut extensions = xr::ExtensionSet::default();
    extensions.khr_android_create_instance = true;
    extensions.ext_local_floor = available.ext_local_floor;
    extensions.fb_display_refresh_rate = available.fb_display_refresh_rate;
    extensions.khr_vulkan_enable2 = true;
    extensions.meta_touch_controller_plus = available.meta_touch_controller_plus;
    super::stereo::foveation::configure(projection, &available, &mut extensions)?;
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
    log(
        false,
        &format!(
            "Android Vulkan runtime {}",
            instance.properties()?.runtime_name
        ),
    );
    let headset = Headset::configured(
        &instance,
        system,
        requested,
        option_env!("EXACT_XR_VALIDATE") == Some("1"),
        mode,
        projection,
        Some(owner),
    )?;
    drop(instance);
    drop(entry);
    app(headset, &manifest)
}
