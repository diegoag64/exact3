//! Standalone OpenXR host. One render thread owns the session, graphics context
//! and game. The activity supplies its lifetime and the current EGL handles.
#[cfg(target_os = "android")]
mod host;
#[cfg(any(target_os = "android", test))]
mod pulse;
#[cfg(target_os = "android")]
pub use host::*;
#[cfg(target_os = "android")]
mod controls;
#[cfg(target_os = "android")]
pub mod scene;
