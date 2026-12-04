//! Presentation-side retained-pose hitstop tracker (LLP 1183.016 V3).
//!
//! Because `Renderer` advances its two pose generations every simulation tick,
//! freezing a display fraction (`phase`) does not hold an impact frame while
//! ticks continue. [`HitstopPoseTracker`] retains the impacted pose snapshot in
//! presentation memory for `N` frames with a deterministic decaying micro-shake
//! and audio bus ducking gain while `Sim` continues stepping unaffected.

use exact_game_math::{Pose, Vec3};

/// Active or idle presentation-side hitstop state for one tracked subject.
#[derive(Clone, Debug)]
pub struct HitstopPoseTracker {
    remaining_frames: u32,
    total_frames: u32,
    frozen_pose: Option<Pose>,
    shake_amplitude: f32,
    duck_gain: f32,
    step_counter: u32,
}

impl Default for HitstopPoseTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl HitstopPoseTracker {
    pub fn new() -> Self {
        Self {
            remaining_frames: 0,
            total_frames: 0,
            frozen_pose: None,
            shake_amplitude: 0.0,
            duck_gain: 1.0,
            step_counter: 0,
        }
    }

    /// Triggers a client-local hitstop holding `impact_pose` for `frames`
    /// presentation frames, with `shake_amplitude` (metres) and audio bus ducking
    /// down to `min_duck_gain` (`0.0..=1.0`).
    pub fn trigger(
        &mut self,
        impact_pose: Pose,
        frames: u32,
        shake_amplitude: f32,
        min_duck_gain: f32,
    ) {
        if frames == 0 {
            return;
        }
        self.remaining_frames = frames;
        self.total_frames = frames;
        self.frozen_pose = Some(impact_pose);
        self.shake_amplitude = shake_amplitude.max(0.0);
        self.duck_gain = min_duck_gain.clamp(0.0, 1.0);
        self.step_counter = 0;
    }

    pub fn is_active(&self) -> bool {
        self.remaining_frames > 0
    }

    /// Advances one presentation frame, returning `(displayed_pose, audio_bus_gain)`.
    ///
    /// While active, `live_pose` is ignored and the retained impact pose (+ decaying
    /// deterministic micro-shake) is returned; once `remaining_frames` reaches zero,
    /// `live_pose` and unity gain (`1.0`) resume seamlessly.
    pub fn sample_frame(&mut self, live_pose: Pose) -> (Pose, f32) {
        if self.remaining_frames == 0 {
            self.frozen_pose = None;
            return (live_pose, 1.0);
        }
        let base = self.frozen_pose.unwrap_or(live_pose);
        let progress = self.remaining_frames as f32 / self.total_frames.max(1) as f32;
        let sign = if self.step_counter.is_multiple_of(2) {
            1.0_f32
        } else {
            -1.0_f32
        };
        let shake = self.shake_amplitude * progress * sign;
        let offset = Vec3::new(shake, shake * 0.5, 0.0);
        let displayed = Pose {
            translation: base.translation + offset,
            rotation: base.rotation,
            scale: base.scale,
        };
        // Smoothly release audio ducking back toward 1.0 over the hitstop duration.
        let bus_gain = self.duck_gain + (1.0 - self.duck_gain) * (1.0 - progress);
        self.remaining_frames -= 1;
        self.step_counter = self.step_counter.wrapping_add(1);
        (displayed, bus_gain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_game_core::Sim;
    use exact_game_drift::{Args, Drift};

    #[test]
    fn holds_displayed_pose_frozen_across_advancing_ticks_without_changing_sim_hash() {
        let mut sim_a = Sim::new::<Drift>(Args::default(), 7, Default::default()).unwrap();
        let mut sim_b = Sim::new::<Drift>(Args::default(), 7, Default::default()).unwrap();

        let impact_pose = Pose {
            translation: Vec3::new(2.0, 3.0, 4.0),
            ..Pose::IDENTITY
        };
        let mut tracker = HitstopPoseTracker::new();
        tracker.trigger(impact_pose, 5, 0.05, 0.35);

        for t in 1..=5_u32 {
            sim_a.step(1);
            sim_b.step(1);
            let live_pose = Pose {
                translation: Vec3::new(2.0 + t as f32 * 5.0, 3.0, 4.0),
                ..Pose::IDENTITY
            };
            let (shown, gain) = tracker.sample_frame(live_pose);
            // Displayed pose stays anchored at impact_pose (+ bounded micro-shake <= 0.05m),
            // NOT jumping to live_pose (+5..25m away).
            assert!((shown.translation.x - impact_pose.translation.x).abs() <= 0.051);
            assert!((0.35..=1.0).contains(&gain));
            assert_eq!(sim_a.hash(), sim_b.hash());
        }
        assert!(!tracker.is_active());
        let after_pose = Pose {
            translation: Vec3::new(40.0, 3.0, 4.0),
            ..Pose::IDENTITY
        };
        let (resumed, gain) = tracker.sample_frame(after_pose);
        assert_eq!(resumed.translation, after_pose.translation);
        assert_eq!(gain, 1.0);
    }
}
