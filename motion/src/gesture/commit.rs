//! Canonical pure-Rust gesture commit projection (`LLP 1215.003` D2, P11).
//!
//! Every host (Web, Apple, Android) consumes [`GestureCommit`] emitted by
//! [`super::GestureRuntime`] on committed `Up` release, eliminating per-host
//! direction heuristics, velocity fallbacks, and multi-event coalescing drift.

/// Native scene wire ID for `NativeEvent::SwipeRight`.
pub const COMMIT_WIRE_SWIPE_RIGHT: u32 = 9;
/// Native scene wire ID for `NativeEvent::SwipeLeft`.
pub const COMMIT_WIRE_SWIPE_LEFT: u32 = 10;
/// Native scene wire ID for `NativeEvent::DetentRelease`.
pub const COMMIT_WIRE_DETENT_RELEASE: u32 = 11;
/// Native scene wire ID for `NativeEvent::HeightRelease`.
pub const COMMIT_WIRE_HEIGHT_RELEASE: u32 = 12;
/// Native scene wire ID for `NativeEvent::TransformRelease`.
pub const COMMIT_WIRE_TRANSFORM_RELEASE: u32 = 13;

/// Committed gesture action kind emitted on pointer release (`LLP 1215.003` D2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GestureCommitKind {
    /// Positive-direction committed swipe (`swiperight`).
    SwipeRight,
    /// Negative-direction committed swipe (`swipeleft`).
    SwipeLeft,
    /// Committed translate detent release (`detentrelease(target, velocity)`).
    DetentRelease {
        /// Settled detent anchor in logical px.
        target: f64,
        /// Signed release velocity in logical px/s.
        velocity: f64,
    },
    /// Committed height drag or height detent release (`heightrelease(height, velocity)`).
    HeightRelease {
        /// Settled non-negative height in logical px.
        height: f64,
        /// Signed release velocity in logical px/s.
        velocity: f64,
    },
    /// Coalesced `photo-transform` release (`transformrelease(x, y, scale, vx, vy, vscale)`).
    TransformRelease {
        /// Target X translation in logical px.
        x: f64,
        /// Target Y translation in logical px.
        y: f64,
        /// Positive clamped target scale (`> 0.0`).
        scale: f64,
        /// Release X velocity in logical px/s.
        vx: f64,
        /// Release Y velocity in logical px/s.
        vy: f64,
        /// Release scale velocity in scale units/s.
        vscale: f64,
    },
}

/// One committed gesture outcome bound to `node` (`LLP 1215.003` D2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GestureCommit {
    /// Node that owns the gesture program.
    pub node: u64,
    /// Typed commit kind and validated finite payload.
    pub kind: GestureCommitKind,
}

impl GestureCommit {
    /// Returns the `NativeEvent` wire ID (`9..=13`) matching `scene/tables/scene.json`.
    pub fn wire_id(&self) -> u32 {
        self.kind.wire_id()
    }

    /// Formats the canonical comma-separated UTF-8 payload for native event intake (`""` for swipe).
    pub fn format_payload(&self) -> String {
        self.kind.format_payload()
    }

    /// Returns `true` when every numeric payload component is finite and in domain.
    pub fn is_valid(&self) -> bool {
        self.kind.is_valid()
    }
}

impl GestureCommitKind {
    /// Returns the `NativeEvent` wire ID (`9..=13`) matching `scene/tables/scene.json`.
    pub fn wire_id(&self) -> u32 {
        match self {
            Self::SwipeRight => COMMIT_WIRE_SWIPE_RIGHT,
            Self::SwipeLeft => COMMIT_WIRE_SWIPE_LEFT,
            Self::DetentRelease { .. } => COMMIT_WIRE_DETENT_RELEASE,
            Self::HeightRelease { .. } => COMMIT_WIRE_HEIGHT_RELEASE,
            Self::TransformRelease { .. } => COMMIT_WIRE_TRANSFORM_RELEASE,
        }
    }

    /// Formats the canonical comma-separated UTF-8 payload consumed by `runner::Event` parsers.
    pub fn format_payload(&self) -> String {
        match *self {
            Self::SwipeRight | Self::SwipeLeft => String::new(),
            Self::DetentRelease { target, velocity } => format!("{target},{velocity}"),
            Self::HeightRelease { height, velocity } => format!("{height},{velocity}"),
            Self::TransformRelease {
                x,
                y,
                scale,
                vx,
                vy,
                vscale,
            } => format!("{x},{y},{scale},{vx},{vy},{vscale}"),
        }
    }

    /// Returns `true` when all numeric values are finite and within domain (`height >= 0`, `scale > 0`).
    pub fn is_valid(&self) -> bool {
        match *self {
            Self::SwipeRight | Self::SwipeLeft => true,
            Self::DetentRelease { target, velocity } => target.is_finite() && velocity.is_finite(),
            Self::HeightRelease { height, velocity } => {
                height.is_finite()
                    && height >= 0.0
                    && height <= f32::MAX as f64
                    && velocity.is_finite()
            }
            Self::TransformRelease {
                x,
                y,
                scale,
                vx,
                vy,
                vscale,
            } => {
                x.is_finite()
                    && y.is_finite()
                    && scale.is_finite()
                    && scale > 0.0
                    && (scale as f32).is_finite()
                    && (scale as f32) > 0.0
                    && vx.is_finite()
                    && vy.is_finite()
                    && vscale.is_finite()
            }
        }
    }
}
