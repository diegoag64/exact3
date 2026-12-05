//! Present identifiers and receipts for one swapchain (LLP 1187.001 B5).
use ash::vk;
use exact_gpu_device::{Presentation, SubmissionId};
use std::{cell::Cell, collections::VecDeque, num::NonZeroU32};

pub(super) const MAX_TIMING_INFOS: usize = 10;
const WAIT_NS: u64 = 2_000_000_000;

#[derive(Default)]
pub(super) struct TimingQueue {
    last: u32,
    pending: VecDeque<Pending>,
}

struct Pending {
    present: NonZeroU32,
    submission: SubmissionId,
    expires: Cell<u64>,
}

impl TimingQueue {
    /// An exhausted sequence forces a replacement before the next acquire.
    pub fn tag(&mut self) -> NonZeroU32 {
        self.last = self
            .last
            .checked_add(1)
            .expect("replace a chain before its present ids wrap");
        self.latest_tag()
    }

    pub fn latest_tag(&self) -> NonZeroU32 {
        NonZeroU32::new(self.last).expect("present tag was issued")
    }

    pub fn exhausted(&self) -> bool {
        self.last == u32::MAX
    }

    pub fn push(
        &mut self,
        present: NonZeroU32,
        submission: SubmissionId,
        submitted_at: u64,
    ) -> Option<SubmissionId> {
        let evicted = if self.pending.len() == MAX_TIMING_INFOS {
            self.pending.pop_front().map(|p| p.submission)
        } else {
            None
        };
        self.pending.push_back(Pending {
            present,
            submission,
            expires: Cell::new(submitted_at.saturating_add(WAIT_NS)),
        });
        evicted
    }

    /// The frame thread knows when its frame began. Its deadline can precede
    /// the provisional deadline derived from when the submission queued.
    pub fn expires(&self, id: SubmissionId, began: u64) -> Option<u64> {
        let p = self.pending.iter().find(|p| p.submission == id)?;
        let expires = began.saturating_add(WAIT_NS);
        p.expires.set(expires);
        Some(expires)
    }

    pub fn earliest_expiry(&self) -> Option<u64> {
        self.pending.iter().map(|p| p.expires.get()).min()
    }

    pub fn expire(&mut self, now: u64, mut answer: impl FnMut(SubmissionId, Presentation)) {
        self.pending.retain(|entry| {
            let open = now < entry.expires.get();
            if !open {
                answer(entry.submission, Presentation::NotReported);
            }
            open
        });
    }

    pub fn reported(
        &mut self,
        report: &vk::PastPresentationTimingGOOGLE,
    ) -> Option<(SubmissionId, Presentation)> {
        let i = self
            .pending
            .iter()
            .position(|p| p.present.get() == report.present_id)?;
        let p = self.pending.remove(i).unwrap();
        // VK_GOOGLE_display_timing reports zero when the engine could not read the time.
        let answer = match report.actual_present_time {
            0 => Presentation::NotReported,
            at => Presentation::Presented { at },
        };
        Some((p.submission, answer))
    }

    pub fn drain(&mut self) -> impl Iterator<Item = SubmissionId> + '_ {
        self.pending.drain(..).map(|p| p.submission)
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    #[cfg(all(test, feature = "surface-tests"))]
    pub fn len(&self) -> usize {
        self.pending.len()
    }
}

#[cfg(test)]
#[path = "../tests/support/timing_queue.rs"]
mod tests;
