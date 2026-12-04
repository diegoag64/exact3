//! Bounded stereo PCM history ring for sample-exact reverse rewind playback
//! (LLP 1183.016 V3).
//!
//! Causal IIR resonators and reverb cannot be run backward by reversing command
//! order; instead, an opt-in fixed-capacity PCM ring captures rendered stereo
//! output and reads frames strictly in reverse during scrub or rewind.

/// Fixed-capacity ring buffer of interleaved stereo `[L, R]` audio frames.
#[derive(Clone, Debug)]
pub struct PcmReverseRing {
    capacity_frames: usize,
    /// Interleaved stereo samples (`capacity_frames * 2`).
    buf: Vec<f32>,
    /// Next frame index to write (`0..capacity_frames`).
    write_head: usize,
    /// Number of valid frames stored (`0..=capacity_frames`).
    len_frames: usize,
}

impl PcmReverseRing {
    /// Creates a ring retaining at most `capacity_frames` stereo frames.
    pub fn new(capacity_frames: usize) -> Self {
        let cap = capacity_frames.max(1);
        Self {
            capacity_frames: cap,
            buf: vec![0.0; cap * 2],
            write_head: 0,
            len_frames: 0,
        }
    }

    /// Number of valid stereo frames currently retained.
    pub fn len_frames(&self) -> usize {
        self.len_frames
    }

    pub fn capacity_frames(&self) -> usize {
        self.capacity_frames
    }

    pub fn clear(&mut self) {
        self.write_head = 0;
        self.len_frames = 0;
    }

    /// Appends interleaved stereo samples (`samples.len()` must be even; trailing
    /// odd sample is ignored). Overwrites oldest frames when full.
    pub fn push_interleaved(&mut self, samples: &[f32]) {
        let frames = samples.len() / 2;
        for f in 0..frames {
            let dst = self.write_head * 2;
            self.buf[dst] = samples[f * 2];
            self.buf[dst + 1] = samples[f * 2 + 1];
            self.write_head = (self.write_head + 1) % self.capacity_frames;
            if self.len_frames < self.capacity_frames {
                self.len_frames += 1;
            }
        }
    }

    /// Reads up to `count_frames` stereo frames in strict reverse order starting
    /// `back_offset_frames` frames behind the newest written frame.
    ///
    /// Returns interleaved `[L, R]` samples in reverse playback order (newest first).
    pub fn read_reversed(&self, back_offset_frames: usize, count_frames: usize) -> Vec<f32> {
        if back_offset_frames >= self.len_frames || count_frames == 0 {
            return Vec::new();
        }
        let avail = (self.len_frames - back_offset_frames).min(count_frames);
        let mut out = Vec::with_capacity(avail * 2);
        for i in 0..avail {
            let steps_back = back_offset_frames + i + 1;
            let idx = (self.write_head + self.capacity_frames
                - (steps_back % self.capacity_frames))
                % self.capacity_frames;
            out.push(self.buf[idx * 2]);
            out.push(self.buf[idx * 2 + 1]);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reverse_ring_handles_wraparound_with_exact_sample_order() {
        let mut ring = PcmReverseRing::new(4);
        // Push 6 stereo frames: frames 0,1 are overwritten; retained frames are 2,3,4,5.
        ring.push_interleaved(&[
            0.0, 0.1, // frame 0
            1.0, 1.1, // frame 1
            2.0, 2.1, // frame 2
            3.0, 3.1, // frame 3
            4.0, 4.1, // frame 4
            5.0, 5.1, // frame 5
        ]);
        assert_eq!(ring.len_frames(), 4);
        let rev = ring.read_reversed(0, 4);
        assert_eq!(rev, vec![5.0, 5.1, 4.0, 4.1, 3.0, 3.1, 2.0, 2.1]);

        // Offset read from 1 frame back returns frames 4 and 3.
        let slice = ring.read_reversed(1, 2);
        assert_eq!(slice, vec![4.0, 4.1, 3.0, 3.1]);
    }
}
