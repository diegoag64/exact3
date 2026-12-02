//! One logical record slot. The reader, writer and exchange each own one buffer.
//! Exchanging indices keeps both sides independent if either thread is suspended.
use std::sync::{
    atomic::{AtomicUsize, Ordering::AcqRel, Ordering::Acquire},
    Mutex,
};

#[derive(Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub sequence: u64,
    pub text: String,
}

const DIRTY: usize = 4;
pub(crate) struct Records {
    middle: AtomicUsize,
    buffers: [Mutex<Option<Snapshot>>; 3],
}
impl Default for Records {
    fn default() -> Self {
        Self {
            middle: 2.into(),
            buffers: Default::default(),
        }
    }
}
impl Records {
    // Each side releases its own index by swap. Only one writer and one reader
    // exist and neither touches the exchanged buffer until it acquires it again.
    pub(crate) fn publish(&self, back: &mut usize, value: Snapshot) -> bool {
        *self.buffers[*back]
            .try_lock()
            .expect("exclusive writer index") = Some(value);
        let previous = self.middle.swap(*back | DIRTY, AcqRel);
        *back = previous & !DIRTY;
        previous & DIRTY == 0
    }
    pub(crate) fn take(&self, front: &mut usize) -> Option<Snapshot> {
        if self.middle.load(Acquire) & DIRTY == 0 {
            return None;
        }
        *front = self.middle.swap(*front, AcqRel) & !DIRTY;
        self.buffers[*front]
            .try_lock()
            .expect("exclusive reader index")
            .take()
    }
}
