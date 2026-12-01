//! Each law runs the ordinary operation and the same operation with one fault.
use super::*;
use std::fmt::Write;
use std::num::NonZeroU32;

mod over_bound {
    use super::Refusal;
    const MAX_RECORD_BYTES: usize = crate::MAX_RECORD_BYTES + 1;
    pub mod record {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/record.rs"));
    }
}

fn record_bound(
    write: impl FnOnce(&mut String, &str) -> Result<Option<u64>, Refusal>,
) -> Result<(), &'static str> {
    let mut out = "{}".to_string();
    let result = write(&mut out, &"x".repeat(MAX_RECORD_BYTES + 1));
    if result.is_err() && out == "{}" {
        Ok(())
    } else {
        Err("record byte bound")
    }
}
#[test]
fn seeded_record_exceeds_bound() {
    let mut record = Record::default();
    record.whole();
    record_bound(|out, text| record.write(1, "label", out, |w| w.write_str(text))).unwrap();
    let mut faulty = over_bound::record::Record::default();
    faulty.whole();
    assert_eq!(
        record_bound(|out, text| faulty.write(1, "label", out, |w| w.write_str(text))),
        Err("record byte bound")
    );
}

mod first_interval {
    use super::{HostTime, NonZeroU32, Placement};
    fn elapsed_periods(_: u64, _: NonZeroU32) -> u128 {
        u128::MAX
    }
    pub mod placement {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/placement.rs"));
    }
}
mod rounded_period {
    use super::{HostTime, NonZeroU32, Placement};
    fn elapsed_periods(age: u64, hz: NonZeroU32) -> u128 {
        u128::from(age / (1_000_000_000 / u64::from(hz.get())))
    }
    pub mod placement {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/placement.rs"));
    }
}

type Place = fn(HostTime, NonZeroU32, u8, HostTime) -> Option<Placement>;
fn intervals(place: Place, hz: u32) -> Result<(), &'static str> {
    for k in 0..=4 {
        for boundary in 0..=6 {
            let edge = boundary * 1_000_000_000 / u64::from(hz);
            for age in edge.saturating_sub(1)..=edge + 1 {
                let window = (1..=k).rev().find(|i| {
                    u128::from(age) * u128::from(hz) < u128::from(k - i + 1) * 1_000_000_000
                });
                let expected = (k != 0).then_some(Placement {
                    offset: window.unwrap_or(1),
                    clamped: window.is_none(),
                });
                if place(HostTime(age), hz.try_into().unwrap(), k, HostTime(0)) != expected {
                    return Err("wrong tick interval or clamp");
                }
            }
        }
    }
    Ok(())
}
#[test]
fn seeded_every_event_on_the_first_tick_is_refused() {
    intervals(place, 100_000_000).unwrap();
    let hz = 100_000_000.try_into().unwrap();
    assert_eq!(place(HostTime(3), hz, 4, HostTime(3)).unwrap().offset, 4);
    assert_eq!(
        first_interval::placement::place(HostTime(3), hz, 4, HostTime(3))
            .unwrap()
            .offset,
        1
    );
    assert_eq!(
        intervals(first_interval::placement::place, 100_000_000),
        Err("wrong tick interval or clamp")
    );
}
#[test]
fn seeded_period_rounded_before_placement() {
    for hz in [60, 90, 120] {
        intervals(place, hz).unwrap();
        assert_eq!(
            intervals(rounded_period::placement::place, hz),
            Err("wrong tick interval or clamp")
        );
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum QueueFault {
    #[default]
    Sound,
    AllowExtraPost,
    CountWaiter,
    ReverseTies,
    RepeatVisit,
}

impl QueueFault {
    pub(super) fn allows_extra<E>(self, input: &Input<'_, E>) -> bool {
        self == Self::AllowExtraPost && matches!(input, Input::Post { .. })
    }

    pub(super) fn prepare<E>(
        self,
        k: u8,
        live: &mut [(HostTime, Message<E>)],
        inputs: &mut Counts,
    ) {
        if self == Self::ReverseTies {
            live.reverse();
        }
        if self == Self::CountWaiter && k == 0 {
            inputs.admitted = live.len();
        }
    }

    pub(super) fn repeat<E>(
        self,
        offset: u8,
        batch: &[(HostTime, Message<E>)],
        tick: &mut impl FnMut(u8, &[(HostTime, Message<E>)]) -> Result<(), Refusal>,
    ) -> Result<(), Refusal> {
        if self == Self::RepeatVisit && !batch.is_empty() {
            tick(offset, batch)?;
        }
        Ok(())
    }
}

fn queue(fault: Option<QueueFault>) -> InputQueue<u8> {
    let mut queue = InputQueue::default();
    queue.fault = fault.unwrap_or(QueueFault::Sound);
    queue
}

fn shared_limit(fault: Option<QueueFault>) -> Result<(), &'static str> {
    let mut q = queue(fault);
    for _ in 0..MAX_INPUTS {
        q.admit(Input::Focus {
            at: HostTime(0),
            focused: true,
        })
        .unwrap();
    }
    if q.admit(Input::Post {
        at: HostTime(1),
        text: "set 9",
    })
    .is_ok()
    {
        return Err("shared input limit");
    }
    Ok(())
}
#[test]
fn seeded_post_bypasses_the_shared_limit() {
    shared_limit(None).unwrap();
    assert_eq!(
        shared_limit(Some(QueueFault::AllowExtraPost)),
        Err("shared input limit")
    );
}

fn fifo(fault: Option<QueueFault>) -> Result<(), &'static str> {
    let mut q = queue(fault);
    q.admit(Input::Post {
        at: HostTime(0),
        text: "set 5",
    })
    .unwrap();
    let counts = [0, 1, 1].map(|k| {
        q.run(HostTime(0), 60.try_into().unwrap(), k, |_, _| Ok(()))
            .unwrap()
            .admitted
    });
    if counts == [0, 1, 0] {
        Ok(())
    } else {
        Err("FIFO count")
    }
}
#[test]
fn seeded_frame_counts_a_waiter_twice() {
    fifo(None).unwrap();
    assert_eq!(fifo(Some(QueueFault::CountWaiter)), Err("FIFO count"));
}

fn tied_order(fault: Option<QueueFault>) -> Result<(), &'static str> {
    let mut q = queue(fault);
    for (stamp, event) in [(2, 7), (1, 3), (2, 5)] {
        q.admit(Input::Device {
            at: HostTime(stamp),
            event,
        })
        .unwrap();
    }
    let mut delivered = vec![];
    q.run(HostTime(2), 60.try_into().unwrap(), 1, |_, batch| {
        for (_, msg) in batch {
            let Message::Device { event, .. } = msg else {
                unreachable!()
            };
            delivered.push(*event);
        }
        Ok(())
    })
    .unwrap();
    if delivered != [3, 7, 5] {
        return Err("recorded intervals");
    }
    Ok(())
}
#[test]
fn seeded_equal_stamps_reordered() {
    tied_order(None).unwrap();
    assert_eq!(
        tied_order(Some(QueueFault::ReverseTies)),
        Err("recorded intervals")
    );
}

fn drain_work(n: u8, fault: Option<QueueFault>) -> Result<(), &'static str> {
    let mut q = queue(fault);
    for event in 0..n {
        q.admit(Input::Device {
            at: HostTime(u64::from(event)),
            event,
        })
        .unwrap();
    }
    let mut visits = 0;
    let mut ticks = 0;
    for k in [0, 4, 4] {
        q.run(
            HostTime(60),
            100_000_000.try_into().unwrap(),
            k,
            |_, batch| {
                ticks += 1;
                visits += batch.len();
                Ok(())
            },
        )
        .unwrap();
        if visits != if k == 0 { 0 } else { usize::from(n) } {
            return Err("extra input visits");
        }
    }
    assert_eq!(ticks, 8);
    Ok(())
}
#[test]
fn each_accepted_input_is_visited_once_at_both_queue_sizes() {
    for n in [8, 64] {
        drain_work(n, None).unwrap();
    }
}
#[test]
fn seeded_a_second_visit_of_every_input_is_refused() {
    for n in [8, 64] {
        assert_eq!(
            drain_work(n, Some(QueueFault::RepeatVisit)),
            Err("extra input visits")
        );
    }
}

mod promoted_pixel {
    use super::Refusal;
    const ROUNDING_BIAS: f32 = 0.75;
    pub mod view {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/view.rs"));
    }
}

#[test]
fn seeded_subpixel_promoted() {
    let points = [0.25, 1.];
    let correct = ViewFacts {
        points,
        scale: 1.,
        safe: [0.; 4],
    };
    let faulty = promoted_pixel::view::ViewFacts {
        points,
        scale: 1.,
        safe: [0.; 4],
    };
    assert!(correct.pixels().is_err());
    assert_eq!(faulty.pixels(), Ok([1, 1]), "session pixels");
}
