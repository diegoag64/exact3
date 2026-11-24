//! A bounded queue from one thread to one other whose ends never wait: a ring of
//! slots made with it, and counts of what was sent and what was taken. A slot is
//! filled before the count that publishes it moves, so a receive that finds nothing
//! published returns at once, and a send that finds the ring full hands its value
//! back. A slot is a lock that only its one holder at a time ever tries, so trying
//! it never fails, and neither end allocates or frees. What the ring holds when
//! both ends are gone is freed with it, by whichever end goes last.
use crate::Seed;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

struct Ring<T> {
    slots: Box<[Mutex<Option<T>>]>,
    sent: AtomicUsize,
    taken: AtomicUsize,
    /// Times a receive went back to a slot to wait for it: a seeded ring's.
    spins: AtomicU64,
    seed: Option<Seed>,
}

/// The ring's sending end.
pub struct Sender<T>(Arc<Ring<T>>);
/// The ring's receiving end.
pub struct Receiver<T>(Arc<Ring<T>>);

/// How long a seeded receive waits for a slot published and not yet filled.
const SPINS: u64 = 1 << 16;

/// A ring of `n` slots.
pub fn ring<T>(n: usize, seed: Option<Seed>) -> (Sender<T>, Receiver<T>) {
    let slots: Box<[_]> = (0..n.max(1)).map(|_| Mutex::new(None)).collect();
    // A lock may be made at its first use: each is used here, where the ring is made.
    slots.iter().for_each(|slot| drop(slot.try_lock()));
    let (sent, taken, spins) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicU64::new(0));
    let ring = Arc::new(Ring {
        slots,
        sent,
        taken,
        spins,
        seed,
    });
    (Sender(ring.clone()), Receiver(ring))
}

impl<T> Ring<T> {
    fn is(&self, seed: Seed) -> bool {
        cfg!(debug_assertions) && self.seed == Some(seed)
    }

    fn slot(&self, at: usize) -> &Mutex<Option<T>> {
        &self.slots[at % self.slots.len()]
    }
}

impl<T> Sender<T> {
    /// Sends `value`, or hands it back when the ring is full.
    pub fn send(&mut self, value: T) -> Result<(), T> {
        self.send_during(value, || {})
    }

    /// As [`Sender::send`], calling `during` once the value is in its slot and
    /// before it is published.
    #[doc(hidden)]
    pub fn send_during(&mut self, value: T, during: impl FnOnce()) -> Result<(), T> {
        let ring = &*self.0;
        let sent = ring.sent.load(Ordering::Relaxed);
        if sent - ring.taken.load(Ordering::Acquire) == ring.slots.len() {
            return Err(value);
        }
        if ring.is(Seed::FreesClosing) && Arc::strong_count(&self.0) == 1 {
            // The seeded ring drops what it is sent with no one to receive it.
            drop(value);
            return Ok(());
        }
        // The seeded ring publishes the slot first, and fills it after.
        let (reserves, mut during) = (ring.is(Seed::Waits), Some(during));
        if reserves {
            ring.sent.store(sent + 1, Ordering::Release);
            if let Some(during) = during.take() {
                during();
            }
        }
        // The receiver tries this slot only once it is published: it is free.
        let Ok(mut slot) = ring.slot(sent).try_lock() else {
            return Err(value);
        };
        *slot = Some(value);
        drop(slot);
        if let Some(during) = during {
            during();
            ring.sent.store(sent + 1, Ordering::Release);
        }
        Ok(())
    }
}

impl<T> Receiver<T> {
    /// The next value published, or none at once.
    pub fn recv(&mut self) -> Option<T> {
        let ring = &*self.0;
        let taken = ring.taken.load(Ordering::Relaxed);
        if taken == ring.sent.load(Ordering::Acquire) {
            return None;
        }
        let take = || ring.slot(taken).try_lock().ok().and_then(|mut s| s.take());
        let mut value = take();
        // The seeded receive waits for a slot published before it was filled, as a
        // channel that publishes first does.
        while value.is_none()
            && ring.is(Seed::Waits)
            && ring.spins.fetch_add(1, Ordering::Relaxed) < SPINS
        {
            std::hint::spin_loop();
            value = take();
        }
        let value = value?;
        ring.taken.store(taken + 1, Ordering::Release);
        Some(value)
    }

    /// Times a receive went back to a slot to wait for it.
    #[doc(hidden)]
    pub fn spins(&self) -> u64 {
        self.0.spins.load(Ordering::Relaxed)
    }
}
