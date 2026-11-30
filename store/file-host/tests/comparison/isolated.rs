//! Strict replies at fixed arrival times with the worker free to serve between requests.

use super::{
    session::{Serve, Session},
    split::{emit_windows, Batches, ServiceWindow, STRICT_BATCHES},
    values::Revisions,
    workload::{edit_batch, shape, Reading},
};
use exact_store_api::{Durability, Store};
use exact_store_file_host::ServiceSeed;
use std::path::Path;
use std::time::{Duration, Instant};

pub(super) struct NativePace<S> {
    pub snapshot: fn(&S) -> (u64, u64, Vec<u32>),
    pub bound: fn(&S, usize, usize, Durability) -> bool,
    pub seed: fn(&mut S, ServiceSeed),
    /// Turns the log's fill on for the measured commits.
    pub fill: fn(&mut S),
    pub unannounced: Serve<S>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Policy {
    Probe,
    Check,
    Previous,
    Uncharged,
    Unannounced,
    /// The check without the log's fill, against the figures before it.
    NoFill,
}

impl Policy {
    fn seed(self) -> ServiceSeed {
        match self {
            Self::Probe | Self::Check | Self::Unannounced | Self::NoFill => ServiceSeed::None,
            Self::Previous => ServiceSeed::PreviousCharge,
            Self::Uncharged => ServiceSeed::NoCharge,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Schedule {
    pub width: u32,
    pub count: u32,
    pub interval_ms: u64,
    pub policy: Policy,
}

fn work_until(store: &mut Session<'_, impl Store>, arrival: Instant) -> ServiceWindow {
    let mut window = ServiceWindow::default();
    while Instant::now() < arrival {
        let (more, end, call) = store.maintain_counted_at().unwrap();
        window.background_wait = end.saturating_duration_since(arrival).min(call.time());
        window.calls.push(call);
        if !more {
            window.idle = end <= arrival;
            break;
        }
    }
    std::thread::sleep(arrival.saturating_duration_since(Instant::now()));
    window
}

pub(super) fn measure<S: Store>(
    reading: Reading<'_>,
    store: &mut Session<'_, S>,
    schedule: Schedule,
    mut revisions: Revisions,
    native: Option<(&NativePace<S>, &Path)>,
) {
    let Schedule {
        width,
        count,
        interval_ms,
        policy,
    } = schedule;
    let phase = format!("isolated-{width}");
    let period = Duration::from_millis(interval_ms);
    let shape = shape(reading.shape);
    let mut next = None;
    let mut batches = Batches::default();
    let mut windows = Vec::new();
    let (mut peak_records, mut peak_extent, mut owed) = (0, 0, 0);
    let (mut bound_replies, mut unbound_wait, mut unbound_long) = (0, 0, 0);
    let started = Instant::now();
    if let Some((native, _)) = native {
        (native.seed)(store.inner_mut(), policy.seed());
        // The history is aged as recorded, without the fill, so its last batch keeps its
        // place among the freezes; the measured commits run with it.
        if policy == Policy::Check {
            (native.fill)(store.inner_mut());
        }
        if policy == Policy::Unannounced {
            store.serve = native.unannounced;
        }
    }
    for n in 0..count {
        let revision = STRICT_BATCHES + n + 1;
        let batch = edit_batch(shape, &mut revisions, reading.edits, width, n, revision);
        let (arrival, background_wait) = match next {
            Some(arrival) => {
                let window = work_until(store, arrival);
                let wait = window.background_wait;
                windows.push(window);
                (arrival, wait)
            }
            None => (Instant::now(), Duration::ZERO),
        };
        let bound = native.is_some_and(|(native, _)| {
            let (bytes, entries) = super::session::request(&batch);
            (native.bound)(store.inner(), bytes, entries, Durability::Strict)
        });
        let reply = store.commit_counted_since(&batch, arrival, background_wait);
        bound_replies += usize::from(bound);
        if !bound {
            unbound_wait = unbound_wait.max(reply.service_calls());
            if reply.service_calls() >= 8 {
                unbound_long += 1;
                if policy == Policy::Check {
                    for call in &reply.calls {
                        println!("reply {} with log room waited through {call}", n + 1);
                    }
                }
            }
        }
        batches.0.push(reply);
        if let Some((native, active)) = native {
            let (records, due, logs) = (native.snapshot)(store.inner());
            let extent = logs
                .into_iter()
                .map(|log| active.join(format!("l{log}")).metadata().unwrap().len())
                .sum();
            peak_records = peak_records.max(records);
            peak_extent = peak_extent.max(extent);
            owed = due;
        }
        if !period.is_zero() && n + 1 < count {
            next = Some(
                arrival
                    .checked_add(period)
                    .expect("choose a shorter interval"),
            );
        }
    }
    if period.is_zero() {
        assert!(windows.is_empty());
        if native.is_some() {
            let mut calls_to_idle = 0;
            loop {
                calls_to_idle += 1;
                if !store.maintain_counted().unwrap().0 {
                    break;
                }
            }
            reading.detail(
                &phase,
                format_args!(
                    r#""peak_records":{peak_records},"peak_extent":{peak_extent},"owed":{owed},"calls_to_idle":{calls_to_idle},"bound_replies":{bound_replies},"unbound_wait":{unbound_wait},"unbound_long":{unbound_long}"#
                ),
            );
            if policy != Policy::Probe {
                let waits = batches.waits();
                let io = batches.io().1;
                let traffic = [
                    io.maintenance_slices,
                    io.write_bytes,
                    io.sync_calls,
                    io.directory_syncs,
                ];
                println!("{} {policy:?}: waits {waits:?}, {bound_replies} met the bound, {unbound_long} replies at eight or more calls with room (max {unbound_wait}), debt/idle {owed}/{calls_to_idle}, work {traffic:?}, {} B of idle copies, {:?}", reading.shape, io.idle_log_bytes, started.elapsed());
                let share = bound_replies * 20 < batches.0.len();
                match policy {
                    Policy::Check | Policy::NoFill => {
                        assert!(share, "{bound_replies} replies met the logs' bound");
                        assert!(waits[1] <= 6 && unbound_long == 0, "reply wait law failed");
                        no_idle_copy(io.idle_log_bytes).unwrap();
                        assert!(
                            owed <= 12 && calls_to_idle <= 12,
                            "closed loop owes more than a flush and a merge"
                        );
                        assert!(
                            peak_records <= 4 << 20,
                            "{peak_records} record bytes exceed 4 MiB"
                        );
                        // Large strict groups use the same work bound with fills enabled.
                        let main = if reading.shape == "mixed-3000" {
                            [1196, 515_664_214, 1362, 185]
                        } else {
                            [1188, 516_508_828, 1329, 175]
                        };
                        assert_eq!(io.fill_log_bytes, 0, "the mixed history filled its log");
                        assert!(traffic.into_iter().zip(main).all(|(seen, old)| seen * 100 <= old * 103),
                            "closed-loop work grew by more than three percent: {main:?} to {traffic:?}");
                    }
                    Policy::Previous | Policy::Uncharged => {
                        assert!(!share, "{policy:?} failed to seed a log-bound wait");
                        println!(
                            "{policy:?} refused: {bound_replies} of {} replies met the logs' bound",
                            batches.0.len()
                        );
                    }
                    Policy::Unannounced => {
                        let refused = no_idle_copy(io.idle_log_bytes).unwrap_err();
                        println!("{policy:?} refused: {refused}");
                    }
                    Policy::Probe => unreachable!(),
                }
                return;
            }
        }
    } else {
        assert_eq!(windows.len(), count as usize - 1);
        let crossings = batches
            .0
            .iter()
            .take(windows.len())
            .filter(|batch| batch.reply >= period)
            .count();
        reading.detail(
            &phase,
            format_args!(r#""crossed_next_arrival":{crossings}"#),
        );
    }
    reading.detail(
        &format!("{phase}-schedule"),
        format_args!(r#""rows_per_batch":{width},"interval_ms":{interval_ms}"#),
    );
    batches.emit(reading, &phase, u64::from(width), count as usize);
    batches.emit_waits(reading);
    emit_windows(reading, &format!("{phase}-between"), &windows);
}

fn no_idle_copy(bytes: u64) -> Result<(), String> {
    if bytes != 0 {
        return Err(format!(
            "queued replies paid {bytes} bytes of idle log copies"
        ));
    }
    Ok(())
}
