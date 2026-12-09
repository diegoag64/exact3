//! Submission-owned per-pass Metal timestamp counter sample buffers (LLP 1232.001 D4).
use super::*;

pub(super) const MAX_TIMESTAMP_PASSES: usize = 2048;

pub(super) struct Submission {
    buffer: Obj<dyn MTLCounterSampleBuffer>,
    passes: Vec<u32>,
    overflow: Vec<u32>,
}

impl Submission {
    pub(super) fn attach_pass(
        &mut self,
        pass: u32,
    ) -> Option<(&ProtocolObject<dyn MTLCounterSampleBuffer>, usize, usize)> {
        let slot = self.passes.len();
        if slot >= MAX_TIMESTAMP_PASSES || (slot + 1) * 2 > self.buffer.sampleCount() {
            self.overflow.push(pass);
            return None;
        }
        self.passes.push(pass);
        Some((&*self.buffer, slot * 2, slot * 2 + 1))
    }
}

pub(super) struct Timestamps {
    set: Obj<dyn MTLCounterSet>,
    base: (u64, u64),
    free: Vec<Obj<dyn MTLCounterSampleBuffer>>,
}

impl Timestamps {
    pub(super) fn new(raw: &ProtocolObject<dyn MTLDevice>) -> Result<Self, String> {
        let set =
            ffi::timestamp_counter_set(raw).ok_or("Metal timestamp counter set unavailable")?;
        let base = ffi::sample_timestamps(raw);
        Ok(Self {
            set,
            base,
            free: Vec::new(),
        })
    }

    pub(super) fn begin(
        &mut self,
        raw: &ProtocolObject<dyn MTLDevice>,
        expected_passes: usize,
    ) -> Result<Submission, String> {
        let cap_passes = expected_passes.clamp(1, MAX_TIMESTAMP_PASSES);
        let needed = (cap_passes * 2)
            .next_power_of_two()
            .clamp(64, MAX_TIMESTAMP_PASSES * 2);
        let buffer = match self.free.iter().position(|buf| buf.sampleCount() >= needed) {
            Some(index) => self.free.swap_remove(index),
            None => ffi::counter_sample_buffer(raw, &self.set, needed)?,
        };
        Ok(Submission {
            buffer,
            passes: Vec::with_capacity(cap_passes),
            overflow: Vec::new(),
        })
    }

    pub(super) fn finish(
        &mut self,
        raw: &ProtocolObject<dyn MTLDevice>,
        sub: Submission,
    ) -> Vec<ReplyBody> {
        let now = ffi::sample_timestamps(raw);
        let samples = ffi::resolve_timestamps(&sub.buffer, sub.passes.len() * 2);
        let mut out = Vec::with_capacity(sub.passes.len() + sub.overflow.len());
        for (slot, pass) in sub.passes.into_iter().enumerate() {
            let nanos = samples
                .as_ref()
                .and_then(|s| convert_ticks(s[slot * 2], s[slot * 2 + 1], self.base, now));
            out.push(ReplyBody::PassTime { pass, nanos });
        }
        for pass in sub.overflow {
            out.push(ReplyBody::PassTime { pass, nanos: None });
        }
        if self.free.len() < 3 {
            self.free.push(sub.buffer);
        }
        out
    }

    pub(super) fn clear(&mut self) {
        self.free.clear();
    }
}

/// Converts a resolved Metal timestamp sample pair into nanoseconds using the
/// device's `sampleTimestamps` CPU/GPU calibration slope. Returns `None` on
/// `MTLCounterErrorValue` or degenerate calibration; never falls back to whole-CB time.
pub(super) fn convert_ticks(
    start: u64,
    end: u64,
    (cpu0, gpu0): (u64, u64),
    (cpu1, gpu1): (u64, u64),
) -> Option<u64> {
    if start == MTLCounterErrorValue || end == MTLCounterErrorValue {
        return None;
    }
    let d_cpu = cpu1.checked_sub(cpu0).filter(|&d| d > 0)?;
    let d_gpu = gpu1.checked_sub(gpu0).filter(|&d| d > 0)?;
    let scale = (d_cpu as f64) / (d_gpu as f64);
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let delta = end.saturating_sub(start);
    let nanos = ((delta as f64) * scale).round();
    (nanos.is_finite() && (0.0..18_446_744_073_709_551_616.0).contains(&nanos))
        .then_some(nanos as u64)
}
