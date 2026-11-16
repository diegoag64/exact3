//! Resolved measurement facts, shared by the scene and the engine interface.
pub use exact_kernel::{AxisOffer, TextMeasureRequest as Measurement, TextStyle as ResolvedStyle};
/// A platform that measures the kernel's ordered, resolved runs and paragraph.
pub trait StyledPlatform {
    fn measure(&self, request: &Measurement<'_>) -> crate::Metrics;
}
