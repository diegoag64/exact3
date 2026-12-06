//! The executor supplies outcomes. Only a shown time measures a stamp.
use crate::FrameTiming;
use exact_game_host::{HostTime, MAX_INPUTS};
use exact_gpu_device::{Presentation, SubmissionId, SurfaceId};
use std::{cmp::Ordering, collections::VecDeque};

/// Ten unanswered targets fit the executor's timing history. Wait for a reply at capacity.
pub const MAX_PICTURES: usize = 10;
/// Ten full batches for pictures or carry, plus a full batch accepted by the world.
pub const MAX_STAMPS: usize = MAX_INPUTS * (MAX_PICTURES + 1);

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcomes {
    pub presented: u64,
    pub skipped: u64,
    pub not_reported: u64,
    /// Stamps closed without measurement, including bound pressure and terminal teardown.
    pub unmeasured: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reading {
    Picture {
        id: SubmissionId,
        update: FrameTiming,
        outcome: Presentation,
    },
    Input {
        stamp: HostTime,
        shown: HostTime,
    },
}
struct Picture {
    id: SubmissionId,
    update: FrameTiming,
    stamps: VecDeque<HostTime>,
    successor: Option<Presentation>,
    committed: bool,
    early: Option<Presentation>,
    command: Option<u32>,
    expires: Option<u64>,
    surface: SurfaceId,
}

pub(super) fn prefer(outcome: &Presentation, buffered: &Presentation) -> bool {
    matches!(
        (outcome, buffered),
        (
            Presentation::Presented { .. },
            Presentation::NotReported | Presentation::PresentSkipped
        ) | (Presentation::PresentSkipped, Presentation::NotReported)
    )
}

#[derive(Default)]
pub(crate) struct Ledger {
    pub(crate) accepted: VecDeque<HostTime>,
    waiting: VecDeque<HostTime>,
    pictures: VecDeque<Picture>,
    /// Each run of this generation's submissions made while one surface was attached: its
    /// first submission and that surface. A typed skip names its own run's surface however
    /// many pictures have settled since.
    #[cfg(not(target_arch = "wasm32"))]
    drawn: Vec<(SubmissionId, SurfaceId)>,
    live: usize,
    pub(crate) counts: Outcomes,
}
impl Ledger {
    pub fn retained(&self) -> usize {
        self.live
    }
    pub fn accept(&mut self, stamp: HostTime) {
        if self.live == MAX_STAMPS {
            let oldest = self
                .pictures
                .iter_mut()
                .map(|p| &mut p.stamps)
                .find(|s| !s.is_empty())
                .unwrap_or(&mut self.waiting);
            // The world's accepted FIFO is at most one batch, smaller than the cap.
            oldest.pop_front().expect("older measured input");
            self.counts.unmeasured += 1;
        } else {
            self.live += 1;
        }
        self.accepted.push_back(stamp);
    }
    pub fn retire(&mut self) {
        self.counts.unmeasured += self.live as u64;
        self.live = 0;
        self.accepted.clear();
        self.waiting.clear();
        self.pictures.clear();
        #[cfg(not(target_arch = "wasm32"))]
        self.drawn.clear();
    }
    /// An omitted present whose successor has answered learns nothing more.
    pub fn settle_known_omissions(&mut self, mut emit: impl FnMut(Reading)) {
        // From the newest, so a settled omission's end reaches an omission before it.
        for i in (0..self.pictures.len()).rev() {
            let p = &self.pictures[i];
            if p.command.is_none() && p.successor.is_some() {
                let p = self.pictures.remove(i).unwrap();
                let end = p.successor.clone();
                self.settle(i, p, end, &mut emit);
            }
        }
    }
    pub fn lose(&mut self, mut emit: impl FnMut(Reading)) {
        while let Some(mut p) = self.pictures.pop_back() {
            // An omitted present could only have shown its inputs through a successor.
            let end = if p.command.is_none() {
                p.successor.take()
            } else {
                None
            };
            self.settle(self.pictures.len(), p, end, &mut emit);
        }
        // The replies of a retired generation answer no picture.
        #[cfg(not(target_arch = "wasm32"))]
        self.drawn.clear();
    }
    pub fn admitted(&mut self, n: usize) {
        if n > 0 && n < self.accepted.len() {
            self.accepted.make_contiguous().sort();
        }
        self.waiting.extend(self.accepted.drain(..n));
    }
    pub fn expiry(&self) -> Option<u64> {
        self.pictures.iter().filter_map(|p| p.expires).min()
    }
    pub fn full(&self) -> bool {
        self.pictures.len() == MAX_PICTURES
    }
    pub fn is_empty(&self) -> bool {
        self.pictures.is_empty()
    }
    pub fn earliest(&self) -> Option<SubmissionId> {
        self.pictures.iter().map(|p| p.id).min_by_key(|id| id.0)
    }
    pub fn picture(
        &mut self,
        id: SubmissionId,
        update: FrameTiming,
        command: Option<u32>,
        surface: SurfaceId,
    ) {
        debug_assert!(!self.full());
        self.pictures.push_back(Picture {
            id,
            update,
            stamps: std::mem::take(&mut self.waiting),
            successor: None,
            committed: false,
            early: None,
            command,
            expires: None,
            surface,
        });
    }
    /// Where a faulted command stands against its submission's mounted present.
    pub fn fault_at(&self, id: SubmissionId, index: u32) -> Option<Ordering> {
        let p = self.pictures.iter().find(|p| p.id == id)?;
        p.command.map(|present| index.cmp(&present))
    }
    /// Records the surface attached when `id` was submitted.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn submitted(&mut self, id: SubmissionId, surface: SurfaceId) {
        if self.drawn.last().is_none_or(|(_, last)| *last != surface) {
            self.drawn.push((id, surface));
        }
    }
    /// The surface attached when this generation submitted `id`, or the current one for a
    /// submission before its first.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn drawn_for(&self, id: SubmissionId, current: SurfaceId) -> SurfaceId {
        let runs = self.drawn.partition_point(|(first, _)| first.0 <= id.0);
        runs.checked_sub(1).map_or(current, |run| self.drawn[run].1)
    }
    /// A withheld present or failed submission can leave its stamps to a successor.
    pub fn withdraw(&mut self, id: SubmissionId, emit: impl FnMut(Reading)) -> bool {
        let Some(i) = self.pictures.iter().position(|p| p.id == id) else {
            return false;
        };
        let p = self.pictures.remove(i).unwrap();
        let end = p.successor.clone();
        self.settle(i, p, end, emit)
    }
    /// Report the surface an omitted present must retry and any early executor outcome.
    pub fn commit(
        &mut self,
        id: SubmissionId,
        expires: impl FnOnce(u64) -> u64,
    ) -> Option<(Option<SurfaceId>, Option<Presentation>)> {
        let p = self.pictures.iter_mut().find(|p| p.id == id)?;
        if p.committed {
            return None;
        }
        p.committed = true;
        if p.command.is_some() {
            p.expires = Some(expires(p.update.clock.began.0));
        }
        Some((p.command.is_none().then_some(p.surface), p.early.take()))
    }
    /// A receipt can stand in for the command acknowledgement at teardown. Until the
    /// retiring replies are compared, only a shown time is final: a fallback waits.
    pub fn confirmed_before_close(
        &mut self,
        fallbacks: bool,
    ) -> Option<(SubmissionId, Presentation)> {
        let p = self.pictures.iter_mut().find(|p| {
            p.early
                .as_ref()
                .is_some_and(|early| fallbacks || matches!(early, Presentation::Presented { .. }))
        })?;
        p.committed = true;
        Some((p.id, p.early.take().unwrap()))
    }
    /// A fault or terminal close still allows the mounted present's own receipt.
    pub fn confirm_presentation(&mut self, id: SubmissionId, in_batch: bool) -> bool {
        let Some(p) = self
            .pictures
            .iter_mut()
            .find(|p| p.id == id && p.command.is_some() && (in_batch || p.early.is_some()))
        else {
            return false;
        };
        p.committed = true;
        true
    }

    pub fn take_confirmed(&mut self, id: SubmissionId) -> Option<Presentation> {
        self.pictures
            .iter_mut()
            .find(|p| p.id == id && p.committed)?
            .early
            .take()
    }
    pub fn answer(
        &mut self,
        id: SubmissionId,
        outcome: Presentation,
        mut emit: impl FnMut(Reading),
    ) -> Option<(bool, Presentation, SurfaceId)> {
        let i = self
            .pictures
            .iter()
            .position(|p| p.id == id && p.command.is_some())?;
        let p = &mut self.pictures[i];
        if p.early
            .as_ref()
            .is_none_or(|buffered| prefer(&outcome, buffered))
        {
            p.early = Some(outcome);
        }
        if !p.committed {
            return None;
        }
        let mut p = self.pictures.remove(i)?;
        let outcome = p.early.take().unwrap();
        let end = match outcome {
            Presentation::Presented { .. } => {
                self.counts.presented += 1;
                Some(outcome.clone())
            }
            Presentation::NotReported => {
                self.counts.not_reported += 1;
                Some(outcome.clone())
            }
            Presentation::PresentSkipped => {
                self.counts.skipped += 1;
                p.successor.clone()
            }
        };
        emit(Reading::Picture {
            id,
            update: p.update,
            outcome: outcome.clone(),
        });
        let surface = p.surface;
        Some((self.settle(i, p, end, emit), outcome, surface))
    }
    fn settle(
        &mut self,
        i: usize,
        mut p: Picture,
        end: Option<Presentation>,
        mut emit: impl FnMut(Reading),
    ) -> bool {
        if let Some(end) = end {
            if let Some(prev) = i.checked_sub(1).and_then(|j| self.pictures.get_mut(j)) {
                prev.successor.get_or_insert(end.clone());
            }
            self.live -= p.stamps.len();
            if let Presentation::Presented { at } = end {
                for stamp in p.stamps {
                    emit(Reading::Input {
                        stamp,
                        shown: HostTime(at),
                    });
                }
            } else {
                self.counts.unmeasured += p.stamps.len() as u64;
            }
            false
        } else {
            let owed = i == self.pictures.len();
            let next = self
                .pictures
                .get_mut(i)
                .map_or(&mut self.waiting, |p| &mut p.stamps);
            p.stamps.append(next);
            *next = p.stamps;
            owed
        }
    }
}
#[cfg(test)]
#[path = "../tests/ledger/mod.rs"]
mod laws;
