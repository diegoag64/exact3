//! One OpenXR frame loop for standalone Quest (EGL) and Windows PC VR (WGL).
#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
pub use android::*;
#[cfg(windows)]
pub mod pcvr;
#[cfg(windows)]
pub use pcvr::log;
#[cfg(windows)]
mod windows_audio;
#[cfg(any(windows, target_os = "android"))]
pub use exact_game_host::MobileAudioController;
#[cfg(windows)]
pub use windows_audio::audio;

#[cfg(any(windows, target_os = "android"))]
mod capture;
#[cfg(any(windows, target_os = "android"))]
mod host;
#[cfg(any(windows, target_os = "android"))]
pub use host::*;
#[cfg(any(windows, target_os = "android"))]
mod controls;
#[cfg(any(windows, target_os = "android", test))]
mod pulse;
#[cfg(any(windows, target_os = "android"))]
pub mod scene;

#[cfg(any(windows, target_os = "android"))]
mod eyes;
#[cfg(any(windows, target_os = "android"))]
pub mod multiview;

#[cfg(any(windows, target_os = "android"))]
pub mod pages;
