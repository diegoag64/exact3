//! The worker's service on format 2 (LLP 1172.026.004.002.002 §3.3): a commit call pays
//! only for itself, slices are owed by the records committed, and at most eight requests
//! go ahead of owed work.
use super::*;
use debt::{Request, CALL_UNITS, LIGHT_RECORD, SLICE_RECORDS};
use exact_store_api::Operation;
use exact_store_web::native::{FRAME, UNIT};

fn mixed(key: u32, revision: u32) -> Operation {
    let mut value = vec![(key % 251) as u8; if key % 2 == 0 { 100 } else { 16 << 10 }];
    let tail = value.len() - 4;
    value[tail..].copy_from_slice(&revision.to_be_bytes());
    Operation::Put(key.to_be_bytes().to_vec(), value)
}

/// What the driver saw: offers refused while the logs had room and those refused at
/// their bound, the full slices owed against the record bytes, and the most a strict
/// batch of 100 wrote and synced in its call.
#[derive(Debug, Default)]
struct Calls {
    refused: u64,
    waits: u64,
    owed: u64,
    units: u64,
    fraction: u64,
    strict: (u64, u64),
}

/// A mixed strict batch writes an engine record, framing for both logs, and one head
/// unit. The first record in an unframed log also writes its segment and adjacent copy,
/// at two tear units, and starts at a unit boundary. Later engine records can start
/// mid-unit even when the strict host frame starts at a tear unit.
fn strict_write_bound(request: &Request, unframed: bool) -> u64 {
    let unit = UNIT as u64;
    let continuation = 8;
    let record = request.record();
    let first = if unframed { unit } else { 1 };
    let engine = continuation * record.saturating_sub(first).div_ceil(unit - continuation);
    let framed = record + engine + FRAME as u64;
    let host = continuation * framed.saturating_sub(unit).div_ceil(unit - continuation);
    framed + host + unit + 2 * unit * u64::from(unframed)
}

fn check_strict_write(io: Io, request: &Request, unframed: bool) -> Result<(), String> {
    let bound = strict_write_bound(request, unframed);
    if io.write_bytes > bound || io.sync_calls != 1 || io.directory_syncs != 0 {
        return Err(format!(
            "a strict batch of 100 wrote {} B (bound {bound}), with {} file barriers and {} directory syncs",
            io.write_bytes, io.sync_calls, io.directory_syncs
        ));
    }
    Ok(())
}

#[test]
fn a_strict_commit_on_an_empty_segment_writes_one_frame_pair() {
    let root = tempfile::tempdir().unwrap();
    let mut h = NativeDirectory::new(1, Options::default())
        .create(root.path(), 1, 1)
        .unwrap();
    let batch = Batch::new((0..100).map(|key| mixed(key, 0))).unwrap();
    let request = Request::measure(&batch);
    assert_eq!(h.witnesses().live_span, 0);
    h.take_io();
    h.commit(&batch, Durability::Strict).unwrap();
    let io = h.take_io();
    check_strict_write(io, &request, true).unwrap();
    assert_eq!(io.write_bytes, strict_write_bound(&request, true));
    assert_eq!(
        (io.write_calls, io.maintenance_slices, io.run_allocations),
        (3, 0, 0)
    );
    let extra = Io {
        write_bytes: io.write_bytes + 2 * UNIT as u64,
        ..io
    };
    let refused = check_strict_write(extra, &request, true).unwrap_err();
    assert!(refused.contains("bound 840808"), "{refused}");
    println!("extra segment frame pair refused: {refused}");
}

/// One request offered at one worker opportunity an offer, the least supply: a slice,
/// then the offer, again while it is refused. Every call is checked to run no
/// maintenance, and every refusal to come from the logs' bound.
fn offer(h: &mut Handle, batch: &Batch, mode: Durability, calls: &mut Calls) -> Result<(), String> {
    let request = Request::measure(batch);
    let entries = request.entries as usize;
    loop {
        h.maintain().unwrap();
        let room = request.admit(h.store.log_occupancy(), &h.options, mode);
        let before = h.store.written().maintained;
        let (owed, fraction, _) = h.service.charge_state();
        let written = h.layout_counts().written;
        let unframed = h.witnesses().live_span == 0;
        h.take_io();
        let reply = h.commit(batch, mode);
        let io = h.take_io();
        if io.maintenance_slices != 0
            || h.store.written().maintained != before
            || h.layout_counts().written != written
        {
            return Err("a commit call wrote a maintenance byte".into());
        }
        match reply {
            Ok(()) => {
                let due = h.owed_slices() - owed;
                calls.owed += due;
                if h.store.written().owes {
                    let multiplier = if h.near_bound() { 2 } else { 1 };
                    let charge = if let Some(filled) = h.store.flush_records() {
                        // A freeze, the filled table's appends, a sync and a root.
                        let steps = 3 + filled.div_ceil(512 << 10);
                        (u128::from(multiplier * steps * request.record()) * u128::from(CALL_UNITS)
                            / u128::from(filled)) as u64
                    } else {
                        multiplier * request.record().div_ceil(SLICE_RECORDS) * CALL_UNITS
                    };
                    let units = calls.fraction + charge;
                    calls.units += units / CALL_UNITS;
                    calls.fraction = units % CALL_UNITS;
                    let replay_room = h
                        .options
                        .replay_bytes
                        .saturating_sub(h.log_occupancy().0 + LIGHT_RECORD);
                    let runway = 1 + replay_room / request.record();
                    let Disk::Two(volume) = &h.disk else {
                        return Err("the native service test requires format 2".into());
                    };
                    let list_full = volume.borrow().layout.tables.len() >= h.options.list_runs;
                    let cap = if list_full && runway <= 2 { 8 } else { 6 };
                    let ordinary = (fraction + charge) / CALL_UNITS;
                    let limit = ordinary.max(cap);
                    if due > limit {
                        return Err(format!(
                            "one commit owed {due} slices, above {limit} (ordinary {ordinary}, list full {list_full}, runway {runway})"
                        ));
                    }
                }
                if entries == 100 && mode == Durability::Strict {
                    calls.strict.0 = calls.strict.0.max(io.write_bytes);
                    calls.strict.1 = calls.strict.1.max(io.sync_calls);
                    check_strict_write(io, &request, unframed)?;
                }
                return Ok(());
            }
            Err(Refusal::Busy) if room.is_err() => calls.waits += 1,
            Err(Refusal::Busy) => calls.refused += 1,
            Err(error) => return Err(format!("{error:?}")),
        }
    }
}

/// A mixed fill of `rows` in batches of 350, every tenth strict, then 100 strict batches
/// of 100 scattered rows, under the worker's service.
fn served(rows: u32, seed: ServiceSeed) -> Result<Calls, String> {
    let root = tempfile::tempdir().unwrap();
    let mut h = NativeDirectory::new(1, Options::default())
        .create(root.path(), 1, 1)
        .unwrap();
    h.seed_service(seed);
    let mut calls = Calls::default();
    for (n, at) in (0..rows).step_by(350).enumerate() {
        let batch = Batch::new((at..rows.min(at + 350)).map(|key| mixed(key, 0))).unwrap();
        let mode = match (n + 1) % 10 {
            0 => Durability::Strict,
            _ => Durability::Relaxed,
        };
        offer(&mut h, &batch, mode, &mut calls)?;
    }
    for n in 0..100 {
        let keys =
            (n * 100..(n + 1) * 100).map(|at| (u64::from(at) * 7_919 % u64::from(rows)) as u32);
        let batch = Batch::new(keys.map(|key| mixed(key, n + 1))).unwrap();
        offer(&mut h, &batch, Durability::Strict, &mut calls)?;
    }
    if calls.refused != 0 {
        return Err(format!("{} offers refused with room", calls.refused));
    }
    Ok(calls)
}

fn check_excess(calls: &Calls, expected: u64) -> Result<(), String> {
    if calls.owed.checked_sub(calls.units) != Some(expected) {
        return Err(format!(
            "{} slices owed for {} ordinary calls, expected an excess of {expected}",
            calls.owed, calls.units
        ));
    }
    Ok(())
}

fn commit_calls(rows: u32, excess: u64) {
    let calls = served(rows, ServiceSeed::None).unwrap();
    let flush_only = served(rows, ServiceSeed::FlushOnly).unwrap();
    println!("{rows} mixed rows: {calls:?}, flush only {flush_only:?}");
    check_excess(&calls, excess).unwrap();
    check_excess(&flush_only, 0).unwrap();
    let missing = check_excess(&flush_only, excess).unwrap_err();
    let gated = served(rows, ServiceSeed::DebtGate).unwrap_err();
    assert!(gated.ends_with(" offers refused with room"), "{gated}");
    let eight = served(rows, ServiceSeed::EightCalls).unwrap_err();
    assert!(
        eight.starts_with("one commit owed 8 slices, above "),
        "{eight}"
    );
    let flat = served(rows, ServiceSeed::OnePerCommit).unwrap();
    let flat = check_excess(&flat, 0).unwrap_err();
    println!("seeds: {gated}; {flat}; {missing}; {eight}");
}

#[test]
fn a_commit_call_pays_only_for_itself_at_3_000_mixed_rows() {
    commit_calls(3_000, 63);
}

#[test]
#[ignore = "24,000 mixed rows, hourly"]
fn a_commit_call_pays_only_for_itself_at_24_000_mixed_rows() {
    commit_calls(24_000, 99);
}

#[test]
fn a_commit_replies_before_its_worker_charge() {
    let root = tempfile::tempdir().unwrap();
    let mut h = NativeDirectory::new(1, Options::default())
        .create(root.path(), 1, 1)
        .unwrap();
    while h.maintain().unwrap() {}
    let batch = |n: u32| Batch::new((0..100).map(|at| mixed(n * 100 + at, 0))).unwrap();
    for n in 0..3 {
        h.commit(&batch(n), Durability::Strict).unwrap();
    }
    let owed = h.owed_slices();
    assert!(owed > 0);
    assert!(h.maintain().unwrap());
    assert_eq!(h.owed_slices(), owed - 1);
    for n in 3..5 {
        h.take_io();
        let owed = h.owed_slices();
        h.commit(&batch(n), Durability::Strict).unwrap();
        let io = h.take_io();
        assert_eq!((io.maintenance_slices, io.sync_calls), (0, 1));
        assert!(h.owed_slices() > owed);
    }
    let batch = batch(5);
    let request = Request::measure(&batch);
    let before = (h.log_occupancy(), h.service.charge_state());
    assert_eq!(h.commit(&batch, Durability::Strict), Err(Refusal::Busy));
    h.withdraw(request.bytes as usize, request.entries as usize);
    assert_eq!((h.log_occupancy(), h.service.charge_state()), before);
    assert_eq!(h.take_io().write_calls, 0);
    assert_eq!(h.get(&500_u32.to_be_bytes()).unwrap(), None);
}

/// A bulk request waits behind owed slices while 64 reads are queued: at most eight go in
/// a row before an owed slice or the bulk request.
fn jumps(seed: ServiceSeed) -> Result<(), String> {
    let root = tempfile::tempdir().unwrap();
    let page = |key: u32, n: u32| Batch::new((0..100).map(|at| mixed(key + at, n))).unwrap();
    // A store stages spares once it has a run: a first session flushes one, and the next
    // session owes its staging, the work the bulk request waits behind.
    let freezing = Options {
        freeze_bytes: 1,
        ..Options::default()
    };
    let host = NativeDirectory::new(1, freezing);
    let mut h = host.create(root.path(), 1, 1).unwrap();
    h.commit(&page(1000, 0), Durability::Strict).unwrap();
    while h.maintain().unwrap() {}
    host.close(h).unwrap();
    let mut h = NativeDirectory::new(1, Options::default())
        .open(root.path(), 1)
        .unwrap();
    h.seed_service(seed);
    h.commit(&page(0, 0), Durability::Strict).unwrap();
    let bulk = page(200, 0);
    let request = Request::measure(&bulk);
    let (bytes, entries) = (request.bytes as usize, request.entries as usize);
    assert!(h.commit_held(bytes, entries), "no slice is owed");
    let (mut queued, mut run, mut slices) = (64, 0, 0);
    loop {
        if queued > 0 && h.jump(true) {
            h.get(&3u32.to_be_bytes()).unwrap();
            queued -= 1;
            run += 1;
            if run > 8 {
                return Err(format!("{run} requests jumped owed work"));
            }
            continue;
        }
        run = 0;
        if h.commit_held(bytes, entries) {
            h.maintain().unwrap();
            slices += 1;
            continue;
        }
        h.commit(&bulk, Durability::Strict).unwrap();
        break;
    }
    if queued == 0 {
        return Err("a bulk request behind 64 reads".into());
    }
    println!(
        "bulk served after {slices} slices, {} requests ahead",
        64 - queued
    );
    Ok(())
}

#[test]
fn eight_requests_jump_owed_work_and_no_more() {
    jumps(ServiceSeed::None).unwrap();
    let refusal = jumps(ServiceSeed::UnlimitedJumps).unwrap_err();
    assert_eq!(refusal, "9 requests jumped owed work");
    println!("{refusal}");
}
