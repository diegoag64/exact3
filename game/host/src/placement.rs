use super::{elapsed_periods, HostTime, Placement};
use std::num::NonZeroU32;

/// For k ticks after n, place s at n + max(1, k − floor(age × hz / 10^9)), with
/// age = max(0, began − s). Monotone in s. With no tick every input waits.
pub fn place(began: HostTime, hz: NonZeroU32, k: u8, stamp: HostTime) -> Option<Placement> {
    if k == 0 {
        return None;
    }
    let age = elapsed_periods(began.0.saturating_sub(stamp.0), hz);
    Some(Placement {
        offset: u128::from(k).saturating_sub(age).max(1) as u8,
        clamped: age >= u128::from(k),
    })
}
