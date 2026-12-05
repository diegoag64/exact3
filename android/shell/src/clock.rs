/// An Activity's launch sample: Unix time minus `CLOCK_BOOTTIME`, read once
/// when the Activity opens. Every wall stamp of that Activity, its callbacks'
/// and its frame host's, adds the elapsed boottime to it (LLP 1183.014 N8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaunchClock(i128);

impl LaunchClock {
    /// Builds the clock from one `(Unix time, CLOCK_BOOTTIME)` reading in nanoseconds.
    pub fn start(sample: impl FnOnce() -> (u64, u64)) -> Self {
        let (realtime, boottime) = sample();
        Self(i128::from(realtime) - i128::from(boottime))
    }

    /// The Unix wall time at a `CLOCK_BOOTTIME` reading.
    pub fn wall_at(self, boottime: u64) -> u64 {
        (self.0 + i128::from(boottime)) as u64
    }
}

#[cfg(any(target_os = "android", target_os = "linux"))]
fn time_ns(clock: rustix::time::ClockId) -> u64 {
    let stamp = rustix::time::clock_gettime(clock);
    stamp.tv_sec as u64 * 1_000_000_000 + stamp.tv_nsec as u64
}

/// `CLOCK_BOOTTIME` now, which counts deep sleep.
#[cfg(any(target_os = "android", target_os = "linux"))]
pub fn boottime_ns() -> u64 {
    time_ns(rustix::time::ClockId::Boottime)
}

/// `CLOCK_MONOTONIC` now, the clock of input and display stamps.
#[cfg(any(target_os = "android", target_os = "linux"))]
pub fn monotonic_ns() -> u64 {
    time_ns(rustix::time::ClockId::Monotonic)
}

#[cfg(any(target_os = "android", target_os = "linux"))]
impl LaunchClock {
    /// Samples the platform's Unix time and boottime at an Activity's launch.
    pub fn for_activity() -> Self {
        Self::start(|| (time_ns(rustix::time::ClockId::Realtime), boottime_ns()))
    }

    #[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
    pub(crate) fn stamps(self) -> (u64, u64) {
        (self.wall_at(boottime_ns()), monotonic_ns())
    }
}

#[cfg(test)]
mod tests;
