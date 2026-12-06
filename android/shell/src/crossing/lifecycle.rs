use super::{Lifecycle, StampedLifecycle, LIFECYCLE_CAPACITY};
use std::collections::VecDeque;
use std::sync::Arc;

pub(super) struct Edge {
    pub(super) stamp: StampedLifecycle,
    pub(super) accepted: bool,
}

struct Post {
    edge: Edge,
    previous: Option<Arc<Post>>,
}

#[derive(Clone, Default)]
pub(super) struct LifecycleInbox {
    newest: Option<Arc<Post>>,
    // Keep a reservation until the frame actually receives the edge.
    booked: usize,
    overflow: usize,
    refused_losses: u8,
    pending_loss: bool,
    pub(super) thermal_revision: u64,
    pub(super) thermal_callback: Option<i32>,
    pub(super) closed: bool,
}

impl LifecycleInbox {
    pub(super) fn post(&mut self, edge: Lifecycle, at_ns: u64, input_ns: u64) -> (bool, bool) {
        if self.closed {
            return (false, false);
        }
        let destroy = edge == Lifecycle::Destroy;
        let accepted = destroy || self.booked < LIFECYCLE_CAPACITY - 1;
        let loss = match edge {
            Lifecycle::Pause => 1,
            Lifecycle::WindowFocus(false) => 2,
            _ => 0,
        };
        self.pending_loss |= loss != 0;
        if accepted || loss & self.refused_losses != loss {
            self.newest = Some(Arc::new(Post {
                edge: Edge {
                    stamp: StampedLifecycle {
                        edge,
                        at_ns,
                        input_ns,
                    },
                    accepted,
                },
                previous: self.newest.take(),
            }));
        }
        if accepted {
            self.booked += 1;
            self.closed = destroy;
            self.refused_losses &= !match edge {
                Lifecycle::Resume => 1,
                Lifecycle::WindowFocus(true) => 2,
                _ => 0,
            };
        } else {
            // One refused loss per focus dimension since its last accepted gain.
            self.overflow = self.overflow.saturating_add(1);
            self.refused_losses |= loss;
        }
        (accepted, true)
    }

    pub(super) fn pending(&self) -> bool {
        self.overflow != 0 || self.newest.is_some()
    }

    // A held key started under focus. A pending loss breaks that hold even
    // if a subsequent pending gain returns focus before the next drain.
    pub(super) fn revokes_hold(&self) -> bool {
        self.closed || self.pending_loss
    }

    pub(super) fn take(&mut self, mut apply: impl FnMut(&Edge)) -> usize {
        self.refused_losses = 0;
        self.pending_loss = false;
        let newest = self.newest.take();
        let mut posts = Vec::new();
        let mut post = newest.as_deref();
        while let Some(entry) = post {
            posts.push(&entry.edge);
            post = entry.previous.as_deref();
        }
        for edge in posts.into_iter().rev() {
            apply(edge);
        }
        std::mem::take(&mut self.overflow)
    }

    pub(super) fn delivered(&mut self, count: usize) {
        self.booked -= count;
    }
}

// A new applied edge shares the entire undelivered prefix with old snapshots.
#[derive(Clone, Default)]
pub(super) struct AppliedLifecycle {
    newest: Option<Arc<AppliedEdge>>,
    len: usize,
}

struct AppliedEdge {
    stamp: StampedLifecycle,
    previous: Option<Arc<AppliedEdge>>,
}

impl AppliedLifecycle {
    pub(super) fn push(&mut self, stamp: StampedLifecycle) {
        self.newest = Some(Arc::new(AppliedEdge {
            stamp,
            previous: self.newest.take(),
        }));
        self.len += 1;
    }

    pub(super) fn len(&self) -> usize {
        self.len
    }

    pub(super) fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub(super) fn newest_first(&self) -> impl Iterator<Item = &StampedLifecycle> {
        std::iter::successors(self.newest.as_deref(), |edge| edge.previous.as_deref())
            .map(|edge| &edge.stamp)
    }

    pub(super) fn take_prefix(&mut self, count: Option<usize>) -> VecDeque<StampedLifecycle> {
        let count = count.unwrap_or(self.len);
        if count == 0 {
            return VecDeque::new();
        }
        let retained = self.len - count;
        let mut records = self.newest_first().copied();
        let suffix: Vec<_> = records.by_ref().take(retained).collect();
        let mut batch = VecDeque::with_capacity(count);
        for stamp in records {
            batch.push_front(stamp);
        }
        *self = Self::default();
        for stamp in suffix.into_iter().rev() {
            self.push(stamp);
        }
        batch
    }
}

#[cfg(test)]
mod tests;
