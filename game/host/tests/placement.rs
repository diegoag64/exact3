//! The oldest interval is open on its left. Equal stamps keep their arrival order.
use exact_game_host::{place, HostTime, Placement};
use std::num::NonZeroU32;

fn oracle(k: u8, stamp: u64) -> Option<Placement> {
    if k == 0 {
        return None;
    }
    let offset = (1..=k)
        .rev()
        .find(|&offset| stamp > 60 - 10 * u64::from(k - offset + 1));
    Some(Placement {
        offset: offset.unwrap_or(1),
        clamped: offset.is_none(),
    })
}

fn intervals(candidate: impl Fn(u8, u64) -> Option<Placement>) -> Result<(), &'static str> {
    for k in 0..=4 {
        for stamp in 0..=61 {
            if candidate(k, stamp) != oracle(k, stamp) {
                return Err("wrong tick interval or clamp");
            }
        }
    }
    Ok(())
}

#[test]
fn stamps_choose_their_tick() {
    intervals(|k, s| {
        place(
            HostTime(60),
            NonZeroU32::new(100_000_000).unwrap(),
            k,
            HostTime(s),
        )
    })
    .unwrap();
}

#[test]
fn placement_is_defined_at_both_ends_of_the_host_clock() {
    let period = NonZeroU32::new(u32::MAX).unwrap();
    assert_eq!(
        place(HostTime(0), period, 4, HostTime(u64::MAX)),
        Some(Placement {
            offset: 4,
            clamped: false
        })
    );
    assert_eq!(
        place(HostTime(u64::MAX), period, 1, HostTime(0)),
        Some(Placement {
            offset: 1,
            clamped: true
        })
    );
}
