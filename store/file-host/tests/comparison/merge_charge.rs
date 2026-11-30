use super::session::{request, Session};
use super::split::{native_activity, Batches};
use super::workload::{
    count_io, drain, edit_batch, edit_history, fill_rows, pending_native, serve, shape, Reading,
};
use super::{
    split::STRICT_BATCHES,
    values::{EditKind, Revisions},
};
use exact_store_api::{Durability, StoreDirectory};
use exact_store_file_host::{Handle, NativeDirectory, ServiceSeed};
use std::{cell::Cell, time::Instant};

const BATCHES: u32 = 1_000;

struct Counts {
    waits: Vec<usize>,
    bound: usize,
    bound_max: usize,
    bound_rewrite_bytes: u64,
    bound_refused: bool,
    room_max: usize,
    totals: [u64; 3],
}

fn measure(
    label: &str,
    bytes: Option<usize>,
    (width, count): (u32, u32),
    seed: ServiceSeed,
    trace: bool,
) -> Counts {
    let mut shape = shape(label);
    shape.value_bytes = bytes;
    let reading = Reading::native_pace(label);
    let temp = tempfile::tempdir().unwrap();
    let directory = NativeDirectory::new(1, Default::default());
    let close = |store| directory.close(store);
    close(directory.create(temp.path(), 1, 1).unwrap()).unwrap();
    let retries = Cell::new(0);
    let mut store = Session::new(
        directory.open(temp.path(), 1).unwrap(),
        &close,
        &Handle::take_io,
        pending_native,
        &native_activity,
        &retries,
        true,
    );
    store.serve = serve;
    store.inner_mut().seed_service(seed);
    fill_rows(shape, &mut store);
    let mut revisions = if width == 100 {
        edit_history(reading, shape, &mut store, false)
    } else {
        Revisions::new(EditKind::Stamp, shape.rows)
    };
    drain(&mut store);
    store.take();

    let start = Instant::now();
    let mut batches = Batches::default();
    let (mut bound, mut bound_max, mut room_max, mut merge_peak, mut credited) = (0, 0, 0, 0, 0);
    let mut bound_rewrite_bytes = 0;
    let mut bound_refused = false;
    for n in 0..count {
        let batch = edit_batch(
            shape,
            &mut revisions,
            EditKind::Stamp,
            width,
            n,
            STRICT_BATCHES + n + 1,
        );
        let (bytes, entries) = request(&batch);
        let held = store
            .inner()
            .log_room_held(bytes, entries, Durability::Strict);
        let before = store.inner().charge_reading();
        let log = store.inner().log_occupancy();
        let retries_before = retries.get();
        let reply = store.commit_counted(&batch, Durability::Strict);
        let after = store.inner().charge_reading();
        let waited = reply.service_calls();
        if held {
            bound += 1;
            if waited > bound_max {
                bound_max = waited;
                bound_rewrite_bytes = before.2;
                bound_refused = retries.get() > retries_before;
            }
        } else {
            room_max = room_max.max(waited);
        }
        merge_peak = merge_peak.max(after.2);
        credited += after.0;
        if trace {
            println!("{label}/{:?} batch {} bound={held} waited={waited} log={log:?} debt_before={before:?} debt_after={after:?} calls=[{}]",
                shape.value_bytes, n + 1, reply.calls.iter().map(ToString::to_string).collect::<Vec<_>>().join(","));
        }
        batches.0.push(reply);
    }
    assert_eq!(batches.0.len(), count as usize);
    let owed = store.inner().owed_slices();
    let (_, mut io) = batches.io();
    let mut drain = 0;
    loop {
        let (more, call) = store.maintain_counted().unwrap();
        count_io(&mut io, call.io);
        drain += 1;
        if !more {
            break;
        }
        assert!(drain < 1_000_000, "maintenance did not settle");
    }
    let totals = [
        io.maintenance_slices,
        io.write_bytes,
        io.sync_calls + io.directory_syncs,
    ];
    let ranks = batches.waits();
    println!("{label}/{:?} {seed:?}: bound={bound} bound_max={bound_max} bound_refused={bound_refused} bound_rewrite_bytes={bound_rewrite_bytes} waits={:?} room_max={room_max} charge={credited} merge_peak={merge_peak} debt/drain={owed}/{drain} totals={totals:?} {:?}",
        shape.value_bytes, &ranks[..4], start.elapsed());
    let mut waits: Vec<_> = batches
        .0
        .iter()
        .map(|reply| reply.service_calls())
        .collect();
    waits.sort_unstable();
    if label == "24000" && bytes == Some(2048) {
        let cumulative: Vec<_> = (0..=*waits.last().unwrap())
            .map(|calls| waits.partition_point(|&wait| wait <= calls))
            .collect();
        println!("apart control ranks: {cumulative:?}");
    }
    Counts {
        waits,
        bound,
        bound_max,
        bound_rewrite_bytes,
        bound_refused,
        room_max,
        totals,
    }
}

#[derive(Clone, Copy)]
enum Limit {
    Inline,
    Mixed,
    Apart,
}

fn pace(read: &Counts, limit: Limit) -> Vec<String> {
    let rank = |percent: usize| read.waits[read.waits.len() * percent / 100 - 1];
    let mut failures = Vec::new();
    if read.bound != 0 {
        failures.push(format!("{} offers met the replay bound", read.bound));
    }
    match limit {
        Limit::Inline => {
            if read.room_max > 8 {
                failures.push(format!("a reply with room waited {} calls", read.room_max));
            }
        }
        Limit::Mixed => {
            let waits = [rank(95), rank(99), rank(100)];
            if waits[0] != 6 || waits[1] > 7 || waits[2] > 8 {
                failures.push(format!(
                    "mixed p95/p99/max {waits:?}, expected 6 and at most 7/8"
                ));
            }
        }
        Limit::Apart => {
            // Every reply rank, as cumulative counts from the flush-only reading.
            for (calls, old) in [144, 742, 999, 1000].into_iter().enumerate() {
                let new = read.waits.partition_point(|&wait| wait <= calls);
                if new < old {
                    failures.push(format!(
                        "{new} replies waited at most {calls} calls, down from {old}"
                    ));
                }
            }
        }
    }
    failures
}

fn large_record_limit(failures: &mut Vec<String>) {
    // Two level-2 runs owe a merge. The 93rd offer reaches the replay bound.
    for (seed, expected) in [
        (ServiceSeed::None, (31, 349, 8)),
        (ServiceSeed::FlushOnly, (31, 351, 7)),
    ] {
        let read = measure("68000", Some(1000), (1000, 93), seed, false);
        let actual = (read.bound, read.bound_max, read.room_max);
        if !read.bound_refused || read.bound_rewrite_bytes < 128 << 20 || actual != expected {
            failures.push(format!(
                "large strict records {seed:?}: replay-bound offers/max wait/max with room {actual:?}, expected {expected:?}; longest wait was refused {} with {} B to rewrite, expected a refusal and at least 128 MiB",
                read.bound_refused, read.bound_rewrite_bytes
            ));
        }
    }
}

pub(super) fn run(trace: bool) {
    // Calls, bytes and barriers through idle on the flush-only charge.
    let histories = [
        ("64000", Some(600), [1289, 465459938, 1450], Limit::Inline),
        ("24000", Some(1000), [1844, 580392662, 1639], Limit::Inline),
        ("64000", Some(200), [448, 153981450, 1168], Limit::Inline),
        ("mixed", None, [3729, 1724250138, 3453], Limit::Mixed),
        ("24000", Some(2048), [1120, 441482222, 1665], Limit::Apart),
    ];
    let mut failures = Vec::new();
    for (shape, bytes, baseline, limit) in histories {
        let read = measure(shape, bytes, (100, BATCHES), ServiceSeed::None, trace);
        if trace {
            continue;
        }
        failures.extend(
            pace(&read, limit)
                .into_iter()
                .map(|failure| format!("{shape}/{bytes:?}: {failure}")),
        );
        if read
            .totals
            .into_iter()
            .zip(baseline)
            .any(|(new, old)| new.abs_diff(old) * 100 > old * 2)
        {
            failures.push(format!(
                "{shape}/{bytes:?}: work {:?} differs by more than 2% from {baseline:?}",
                read.totals
            ));
        }
    }
    if !trace {
        for (seed, expected) in [
            (ServiceSeed::FlushOnly, "21 offers met the replay bound"),
            (
                ServiceSeed::UncappedRewrite,
                "a reply with room waited 35 calls",
            ),
        ] {
            let read = measure("64000", Some(600), (100, BATCHES), seed, false);
            let refusals = pace(&read, Limit::Inline);
            if refusals == [expected] {
                println!("{seed:?} refused at 600 B: {expected}");
            } else {
                failures.push(format!(
                    "{seed:?} did not fail for {expected}: {refusals:?}"
                ));
            }
        }
        let eight = measure(
            "mixed",
            None,
            (100, BATCHES),
            ServiceSeed::EightCalls,
            false,
        );
        let refusal = pace(&eight, Limit::Mixed);
        if refusal == ["mixed p95/p99/max [8, 8, 8], expected 6 and at most 7/8"] {
            println!("EightCalls refused: {}", refusal[0]);
        } else {
            failures.push(format!(
                "EightCalls did not fail for the mixed wait ranks: {refusal:?}"
            ));
        }
        large_record_limit(&mut failures);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
