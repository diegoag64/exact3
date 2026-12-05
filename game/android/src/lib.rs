//! Opt-in Android standalone Vulkan game host over `exact-game-mount`
//! (LLP 1183.026, LLP 1183.014 N3–N10).
//!
//! Non-Android games link zero bytes of `exact-game-android`.
//! Inherits `Handle`, `WindowId`, 1 s bounded `WindowWait`, `Notices`,
//! `Lifecycle`, and `FrameHost` directly from `exact-game-mount`.
#![forbid(unsafe_code)]

mod facts;
mod host;
mod input;
mod keys;
mod pressure;
mod save;

#[cfg(target_os = "android")]
pub use exact_android_shell::android;
pub use exact_android_shell::boundary::Surface as SurfaceStage;
pub use facts::facts_from_holder_pixels;
#[cfg(any(target_os = "android", target_os = "linux"))]
pub use host::PlatformClocks;
pub use host::{AndroidClocks, AndroidFrameHost, AndroidSurfaceOps, ANDROID_FORMAT};
pub use input::{
    AndroidEvent, AndroidInputAdapter, AndroidKeyAction, AndroidMotionAction, AndroidMotionSample,
    AndroidTouchBatch,
};
pub use keys::{android_keycode_to_physical, KEY_TABLE};
pub use pressure::{map_memory_trim, map_thermal_status, PressureTracker};
pub use save::{AtomicSaveWriter, SaveSeq};
