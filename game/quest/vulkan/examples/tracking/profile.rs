//! One scene interval per submission, plus a final draw for shared textures.
//! Collect replies by submission id. Exclude startup and allow a second for
//! asynchronous replies to arrive before the normal session drain.
use super::{Result, StereoFrame};
use exact_game_quest_vulkan::log;
use exact_gpu_device::{Reply, ReplyBody, SampleCount, SubmissionId};

pub const PRESENT: u32 = 2;
const SECOND: i64 = 1_000_000_000;

#[derive(Default)]
pub struct Profile {
    base: Option<u64>,
    shared: bool,
    direct: Option<SampleCount>,
    eyes: Vec<Option<[Option<u64>; 2]>>,
    sizes: Option<[exact_gpu_device::Size; 2]>,
    periods: Vec<u64>,
    gaps: Vec<u64>,
    previous: Option<i64>,
    excluded: usize,
    last_hz: Option<f32>,
}

fn at_target(hz: Option<f32>, period: i64) -> bool {
    hz.is_some_and(|r| (r - 90.).abs() < 0.1) && period.abs_diff(SECOND / 90) < 100_000
}

impl Profile {
    pub fn new(direct: Option<SampleCount>) -> Self {
        Self {
            direct,
            ..Self::default()
        }
    }
    pub fn observe(&mut self, pair: &StereoFrame, elapsed: i64) {
        for reply in &pair.replies {
            self.record(reply);
        }
        if !(2 * SECOND..19 * SECOND).contains(&elapsed) {
            return;
        }
        self.last_hz = pair.display_hz;
        let period = pair.period.as_nanos();
        if !pair.focused || !pair.input.head_tracked || !at_target(pair.display_hz, period) {
            self.previous = None;
            self.excluded += 1;
            return;
        }
        if let Some(last) = self.previous.replace(elapsed) {
            self.gaps.push(elapsed.saturating_sub(last).max(0) as u64);
        }
        self.periods.push(period as u64);
        self.sizes = Some(pair.sizes);
        self.include(pair.submissions);
    }

    fn include(&mut self, [left, right]: [SubmissionId; 2]) {
        let base = *self.base.get_or_insert(left.0);
        // Excluded pairs leave holes in the submission sequence.
        self.shared = left == right;
        self.eyes.resize((left.0 - base) as usize, None);
        self.eyes.push(Some([None; 2]));
        if !self.shared {
            debug_assert_eq!(right.0, left.0 + 1);
            self.eyes.push(Some([None; 2]));
        }
    }

    fn record(&mut self, reply: &Reply) {
        let Some(index) = self
            .base
            .and_then(|base| reply.submission.0.checked_sub(base))
        else {
            return;
        };
        let Some(Some(eye)) = self.eyes.get_mut(index as usize) else {
            return;
        };
        let ReplyBody::PassTime { pass, nanos } = reply.body else {
            return;
        };
        let scene_pass = if self.shared { 0 } else { (index % 2) as u32 };
        if pass == PRESENT {
            eye[1] = nanos;
        } else if pass == scene_pass {
            eye[0] = nanos;
        }
    }

    fn timings(&self) -> (Vec<u64>, Vec<u64>) {
        let mut scene = Vec::new();
        let mut present = Vec::new();
        let width = if self.shared { 1 } else { 2 };
        for pair in self.eyes.chunks_exact(width) {
            if !pair.iter().all(|eye| {
                matches!(eye, Some([Some(_), final_draw]) if final_draw.is_none() == self.direct.is_some())
            }) {
                continue;
            }
            for [scene_time, draw_time] in pair.iter().flatten() {
                scene.extend(*scene_time);
                present.extend(*draw_time);
            }
        }
        (scene, present)
    }

    pub fn report(self) -> Result<()> {
        if self.direct.is_some() && self.eyes.iter().flatten().any(|x| x[1].is_some()) {
            return Err("unexpected presentation timestamp on the direct path".into());
        }
        let (scene, present) = self.timings();
        let complete = if self.shared {
            scene.len()
        } else {
            scene.len() / 2
        };
        let labels = if self.shared {
            ["scene GPU per pair", "presentation GPU per pair"]
        } else {
            ["scene GPU per eye", "presentation GPU per eye"]
        };
        if let Some([l, r]) = self.sizes {
            let samples = match self.direct.unwrap_or(SampleCount::One) {
                SampleCount::One => 1,
                SampleCount::Two => 2,
                SampleCount::Four => 4,
            };
            log(
                false,
                &format!(
                    "Profile eyes {}x{} {}x{} {samples}x",
                    l.width, l.height, r.width, r.height
                ),
            );
        }
        let hz = self
            .last_hz
            .map_or_else(|| "unknown".into(), |hz| hz.to_string());
        let eligible = self.periods.len();
        let excluded = self.excluded;
        log(
            false,
            &format!(
                "Profile last display {hz} Hz, {eligible} eligible pairs, \
                 {excluded} excluded, {complete} timed pairs"
            ),
        );
        for (label, values) in [
            ("predicted period", self.periods),
            ("predicted time gap", self.gaps),
            (labels[0], scene),
            (labels[1], present),
        ] {
            if let Some([p95, p99, max]) = distribution(values) {
                log(
                    false,
                    &format!("Profile {label} ms p95={p95:.3} p99={p99:.3} max={max:.3}"),
                );
            }
        }
        if complete < 15 * 90 {
            return Err("insufficient timed stereo pairs at 90 Hz (need 1350)".into());
        }
        log(false, "Profile 90 Hz check passed");
        Ok(())
    }
}

fn distribution(mut samples: Vec<u64>) -> Option<[f64; 3]> {
    if samples.is_empty() {
        return None;
    }
    samples.sort_unstable();
    Some([95, 99, 100].map(|p| samples[(samples.len() * p).div_ceil(100) - 1] as f64 / 1_000_000.))
}

#[cfg(test)]
mod tests;
