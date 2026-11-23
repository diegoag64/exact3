//! The clock: how many ticks are due at a time, and the phase to draw at.
use crate::Seed;
use std::time::Duration;

const SECOND: u128 = 1_000_000_000;
/// The largest phase below one; one itself would draw the later tick as settled.
const BELOW_ONE: f32 = 1.0 - f32::EPSILON / 2.0;

/// Counts ticks against time. Time is kept as nanoseconds times the rate, so a
/// tick is exactly one second of it and nothing is lost to rounding.
///
/// It plays the time since its last reading. A reading adds at most `cap` ticks'
/// time, so after a stall `cap` ticks run and the fraction owed before it is kept
/// (time away is not played), as the web host's clock does. A reading earlier
/// than the last adds nothing. After `stop` (rest, suspension, a pause), the next
/// reading starts from then. A held run reads no clock: its script runs the ticks.
#[derive(Clone, Debug, Default)]
pub struct Clock {
    hz: u32,
    cap: u64,
    last: Option<Duration>,
    owed: u128,
    #[doc(hidden)]
    pub seed: Option<Seed>,
}

impl Clock {
    /// A live clock at `hz` ticks a second that runs at most `cap` ticks a reading.
    pub fn live(hz: u32, cap: u64) -> Clock {
        assert!(
            hz > 0 && cap > 0,
            "a clock needs a rate and a cap; fix: give both above zero"
        );
        Clock {
            hz,
            cap,
            ..Clock::default()
        }
    }

    fn seeded(&self, seed: Seed) -> bool {
        cfg!(debug_assertions) && self.seed == Some(seed)
    }

    /// The ticks due at `now` (time since any fixed start) and the phase between the
    /// last two ticks to draw at, in `0..1`.
    pub fn due(&mut self, now: Duration) -> (u64, f32) {
        let last = *self.last.get_or_insert(now);
        let since = now.saturating_sub(last);
        self.last = Some(if self.seeded(Seed::ReadsGoBack) {
            now
        } else {
            now.max(last)
        });
        let (most, added) = (
            u128::from(self.cap) * SECOND,
            since.as_nanos() * u128::from(self.hz),
        );
        self.owed = match self.seeded(Seed::CapsTheSum) {
            true => (self.owed + added).min(most + SECOND - 1),
            false => self.owed + added.min(most),
        };
        let ticks = (self.owed / SECOND).min(u128::from(self.cap));
        self.owed -= ticks * SECOND;
        let phase = (self.owed as f64 / SECOND as f64) as f32;
        (
            ticks as u64,
            if self.seeded(Seed::CapsTheSum) {
                phase
            } else {
                phase.min(BELOW_ONE)
            },
        )
    }

    /// The time from the last reading until the next tick is due.
    pub fn until_next(&self) -> Duration {
        let hz = u128::from(self.hz);
        Duration::from_nanos((SECOND - self.owed.min(SECOND)).div_ceil(hz) as u64)
    }

    /// The time one tick takes.
    pub fn period(&self) -> Duration {
        Duration::from_nanos((SECOND / u128::from(self.hz)) as u64)
    }

    /// The time until the next reading is not played: the next reading starts then.
    pub fn stop(&mut self) {
        (self.last, self.owed) = (None, 0);
    }
}
