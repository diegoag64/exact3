//! Standalone development probe. Activity and JNI references live for this call.
#![cfg(target_os = "android")]
#![deny(unsafe_op_in_unsafe_fn)]

mod tracking;
use exact_game_quest_vulkan::android::{self, jni, log};

/// # Safety
/// Called only by the packaged QuestActivity on its attached rendering thread.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_dev_exact_quest_QuestActivity_run(
    env: *mut jni::JNIEnv,
    activity: jni::jobject,
    shaders: jni::jbyteArray,
) {
    let direct = option_env!("EXACT_VK_DIRECT") == Some("1");
    let profile = option_env!("EXACT_VK_PROFILE") == Some("1");
    let msaa4 = option_env!("EXACT_VK_MSAA4") == Some("1");
    let mut requested = if profile {
        exact_gpu_device::Capabilities::TIMESTAMP_QUERIES
    } else {
        Default::default()
    };
    let samples = if msaa4 {
        requested = requested | exact_gpu_device::Capabilities::TRANSIENT_ATTACHMENTS;
        exact_gpu_device::SampleCount::Four
    } else {
        exact_gpu_device::SampleCount::One
    };
    let mode = if option_env!("EXACT_VK_MULTIVIEW") == Some("1") {
        exact_game_quest_vulkan::StereoMode::Multiview
    } else {
        exact_game_quest_vulkan::StereoMode::TwoPass
    };
    // SAFETY: Java owns this thread and all three arguments until we return.
    // The shared example consumes the headset inside this call.
    let result = std::panic::catch_unwind(|| unsafe {
        let app = |headset, bytes: &[u8]| {
            tracking::run_with_manifest(headset, bytes, profile, direct.then_some(samples))
        };
        if option_env!("EXACT_VK_FOVEATED") == Some("1") {
            android::run_foveated(env, activity, shaders, requested, app)
        } else {
            android::run_with_mode(env, activity, shaders, requested, mode, app)
        }
    });
    match result {
        Ok(Ok(())) => log(false, "Standalone Vulkan tracking complete"),
        Ok(Err(e)) => log(true, &format!("Standalone Vulkan tracking failed: {e}")),
        Err(_) => log(true, "Standalone Vulkan tracking panicked"),
    }
}
