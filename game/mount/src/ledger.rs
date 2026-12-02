//! The executor supplies outcomes. Only a shown time measures a stamp.
use crate::FrameTiming;
use exact_game_host::{HostTime, MAX_INPUTS};
use exact_gpu_device::{Presentation, SubmissionId};
use std::collections::VecDeque;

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
    missed_extent: bool,
    expires: Option<u64>,
}
#[derive(Default)]
pub(crate) struct Ledger {
    pub(crate) accepted: VecDeque<HostTime>,
    waiting: VecDeque<HostTime>,
    pictures: VecDeque<Picture>,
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
    }
    pub fn lose(&mut self) {
        while let Some(mut p) = self.pictures.pop_back() {
            p.stamps.append(&mut self.waiting);
            self.waiting = p.stamps;
        }
    }
    pub fn admitted(&mut self, n: usize) {
        self.waiting.extend(self.accepted.drain(..n));
    }
    pub fn expiry(&self) -> Option<u64> {
        self.pictures.iter().filter_map(|p| p.expires).min()
    }
    pub fn full(&self) -> bool {
        self.pictures.len() == MAX_PICTURES
    }
    pub fn picture(&mut self, id: SubmissionId, update: FrameTiming, missed_extent: bool) {
        debug_assert!(!self.full());
        self.pictures.push_back(Picture {
            id,
            update,
            stamps: std::mem::take(&mut self.waiting),
            successor: None,
            committed: false,
            early: None,
            missed_extent,
            expires: None,
        });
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
    /// Report whether the omitted present needs a retry and any early executor outcome.
    pub fn commit(
        &mut self,
        id: SubmissionId,
        expires: impl FnOnce(u64) -> u64,
    ) -> Option<(bool, Option<Presentation>)> {
        let p = self.pictures.iter_mut().find(|p| p.id == id)?;
        if p.committed {
            return None;
        }
        p.committed = true;
        if !p.missed_extent {
            p.expires = Some(expires(p.update.clock.began.0));
        }
        Some((p.missed_extent, p.early.take()))
    }
    /// A shown time is itself proof the present ran if loss prevents its command acknowledgement.
    pub fn shown_before_loss(&mut self) -> Option<(SubmissionId, Presentation)> {
        let p = self
            .pictures
            .iter_mut()
            .find(|p| matches!(p.early, Some(Presentation::Presented { .. })))?;
        p.committed = true;
        Some((p.id, p.early.take().unwrap()))
    }
    pub fn answer(
        &mut self,
        id: SubmissionId,
        outcome: Presentation,
        mut emit: impl FnMut(Reading),
    ) -> Option<bool> {
        let i = self.pictures.iter().position(|p| p.id == id)?;
        if self.pictures[i].missed_extent {
            return None;
        }
        if !self.pictures[i].committed {
            self.pictures[i].early.get_or_insert(outcome);
            return None;
        }
        let p = self.pictures.remove(i)?;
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
            outcome,
        });
        Some(self.settle(i, p, end, emit))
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
