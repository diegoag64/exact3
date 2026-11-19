use super::*;
use exact_store_api::{Bound, Operation};
use std::time::{Duration, Instant};

const LOGICAL_ROW: u64 = 20;
const ENTRY: u64 = LOGICAL_ROW + 6;
const POINT: &str = "point lookup read more than one run block";
const RANGE: &str = "200-row range read more than three run blocks";
const COMMIT: &str = "strict commit below pressure exceeded six file calls";
const OPEN: &str = "open exceeded its manifest, run metadata and log reads";
const FLUSH: &str = "one maintenance slice flushed more than one file";
const SLICE_CALLS: &str = "maintenance exceeded its file call budget";
const SLICE: &str = "maintenance wrote past its slice";
const AMPLIFICATION: &str = "churn exceeded 16 bytes written per logical byte";

fn batch(keys: std::ops::Range<u32>, byte: u8) -> Batch {
    Batch::new(keys.map(|key| Operation::Put(key.to_be_bytes().to_vec(), vec![byte; 16]))).unwrap()
}

#[derive(Default)]
struct Slices {
    publications: usize,
    slices: usize,
    peak_bytes: u64,
    peak_calls: u64,
    peak_flushes: u64,
    peak_time: Duration,
}

impl Slices {
    fn drain(
        &mut self,
        driver: &Driver,
        disk: &Files,
        store: &mut WebStore<CountedFiles>,
    ) -> Result<(), &'static str> {
        for _ in 0..4096 {
            serve(disk, store, true);
            let prior = store.state.run;
            let before = driver.host.counts.get();
            let start = Instant::now();
            let more = store.maintain().unwrap();
            self.peak_time = self.peak_time.max(start.elapsed());
            let after = driver.host.counts.get();
            let flushes = after.flushes - before.flushes;
            let written = after.written_bytes - before.written_bytes;
            let calls = after.total() - before.total();
            self.slices += 1;
            self.peak_bytes = self.peak_bytes.max(written);
            self.peak_calls = self.peak_calls.max(calls);
            self.peak_flushes = self.peak_flushes.max(flushes);
            let budget = driver.options.slice_bytes as u64;
            if flushes > 1 {
                return Err(FLUSH);
            }
            if written > budget.max(format::UNIT) {
                return Err(SLICE);
            }
            if calls > 4 * (budget / (format::UNIT - 4)) + 11 {
                return Err(SLICE_CALLS);
            }
            if prior != store.state.run {
                self.publications += 1;
            }
            if !more {
                serve(disk, store, true);
                return Ok(());
            }
        }
        panic!("maintenance never settled");
    }
}

fn law(rows: u32, defect: Defect) -> Result<(), &'static str> {
    let dir = Path::new("");
    let mut driver = Driver::new(TestHost::default());
    driver.inner.options.rewrite_floor = 16 * 1024;
    driver.inner.options.slice_bytes = 16 * 1024;
    let disk = driver.prepare(dir);
    let mut store = driver.inner.open(dir, 1).unwrap();
    const BATCH: u32 = 1024;
    for start in (0..rows).step_by(BATCH as usize) {
        store
            .commit(
                &batch(start..rows.min(start + BATCH), 41),
                Durability::Relaxed,
            )
            .unwrap();
    }
    store.commit(&Batch::default(), Durability::Strict).unwrap();
    let mut initial = Slices::default();
    initial.drain(&driver, &disk, &mut store)?;
    assert_eq!(initial.publications, 1);
    let file = store.state.run.unwrap();
    let counts = &driver.host.counts;
    store.defect = defect;

    let key = rows / 2;
    counts.set(Calls::default());
    let time = Instant::now();
    assert_eq!(store.get(&key.to_be_bytes()), Ok(Some(vec![41; 16])));
    let point_time = time.elapsed();
    let point = counts.get();
    if point.total() != 1 || point.reads != 1 || point.read_bytes > 4096 {
        return Err(POINT);
    }

    let lower = (key - 100).to_be_bytes();
    let upper = (key + 101).to_be_bytes();
    let mut range_reads = 0;
    let mut range_time = Duration::ZERO;
    for reverse in [false, true] {
        counts.set(Calls::default());
        let time = Instant::now();
        let mut visited = 0;
        let range = Range {
            lo: Bound::Excluded(&lower),
            hi: Bound::Excluded(&upper),
            limit: 200,
            reverse,
        };
        store
            .range(range, &mut |key_bytes, value| {
                let found = u32::from_be_bytes(key_bytes.try_into().unwrap());
                assert_eq!(
                    found,
                    if reverse {
                        key + 100 - visited
                    } else {
                        key - 99 + visited
                    }
                );
                assert_eq!(value, [41; 16]);
                visited += 1;
                true
            })
            .unwrap();
        range_time = range_time.max(time.elapsed());
        assert_eq!(visited, 200);
        let read = counts.get();
        if read.reads > 3 || read.total() != read.reads || read.read_bytes > 3 * 4096 {
            return Err(RANGE);
        }
        range_reads = range_reads.max(read.reads);
    }

    let blocks = &store.run.as_ref().unwrap().blocks;
    for reverse in [false, true] {
        for (limit, visited, reads) in [(1, 1, 1), (usize::MAX, 314, 2)] {
            counts.set(Calls::default());
            let mut delivered = 0;
            store
                .range(
                    Range {
                        lo: Bound::Included(&blocks[0].first),
                        hi: Bound::Excluded(&blocks[2].first),
                        reverse,
                        limit,
                    },
                    &mut |_, _| {
                        delivered += 1;
                        true
                    },
                )
                .unwrap();
            assert_eq!(delivered, visited);
            assert_eq!((counts.get().total(), counts.get().reads), (reads, reads));
        }
    }

    // Give the commit work to defer, while remaining below the pressure bound.
    let trigger = driver
        .options
        .rewrite_floor
        .max(file.length / driver.options.rewrite_ratio.get());
    let mut added = 0;
    while store.log.record_bytes <= trigger {
        let end = (added + BATCH).min(rows);
        assert!(end > added);
        store
            .commit(&batch(added..end, 41), Durability::Relaxed)
            .unwrap();
        added = end;
    }
    assert!(store.owes_work());
    counts.set(Calls::default());
    let time = Instant::now();
    store.commit(&batch(0..1, 41), Durability::Strict).unwrap();
    let strict_time = time.elapsed();
    let strict = counts.get();
    if (
        strict.lengths,
        strict.reads,
        strict.writes,
        strict.flushes,
        strict.trims,
    ) != (2, 2, 1, 1, 0)
    {
        return Err(COMMIT);
    }
    // Settle the setup writes before starting the churn's numerator.
    initial.drain(&driver, &disk, &mut store)?;

    let mut churn = Slices::default();
    let mut charged_padding = 0;
    let batch_size = if rows == 1_000 { 64 } else { BATCH };
    let churn_time = Instant::now();
    counts.set(Calls::default());
    for start in (0..rows).step_by(batch_size as usize) {
        let before = store.log.end;
        let written = counts.get().written_bytes;
        store
            .commit(
                &batch(start..rows.min(start + batch_size), 42),
                Durability::Relaxed,
            )
            .unwrap();
        charged_padding +=
            (store.log.end - before).saturating_sub(counts.get().written_bytes - written);
        churn.drain(&driver, &disk, &mut store)?;
        if counts.get().written_bytes + charged_padding > 16 * u64::from(rows) * LOGICAL_ROW {
            return Err(AMPLIFICATION);
        }
    }
    let churn_wall = churn_time.elapsed();
    assert!(churn.publications > 0);
    let churn_bytes = counts.get().written_bytes;
    let amplification =
        (churn_bytes + charged_padding) as f64 / (u64::from(rows) * LOGICAL_ROW) as f64;

    // Read near the ordinary rewrite threshold without starting another rewrite.
    let trigger = driver
        .options
        .rewrite_floor
        .max(store.state.run.unwrap().length / driver.options.rewrite_ratio.get());
    let extra = (trigger
        .saturating_sub(store.log.record_bytes)
        .saturating_sub(4096)
        / (ENTRY + 1))
        .min(rows.into()) as u32;
    for start in (0..extra).step_by(BATCH as usize) {
        store
            .commit(
                &batch(start..extra.min(start + BATCH), 42),
                Durability::Relaxed,
            )
            .unwrap();
    }
    let live = store.live();
    let run = store.state.run.unwrap();
    let log_bytes = disk.clone().len(live).unwrap();
    // Capture identical replay input for both epochs, including the relaxed appends.
    disk.clone().flush(live).unwrap();
    let run_image = disk.crash().resolve("-").unwrap();
    let footer = &run_image[&run.number][run.length as usize - 32..];
    let index_at = format::u64_at(footer, 0).unwrap();
    let index_len = format::u32_at(footer, 8).unwrap() as usize;
    driver.close(store).unwrap();
    println!("{rows} rows | get: {} block, {point_time:?} | range: {range_reads} blocks, {range_time:?} | strict: {} calls, {strict_time:?} | slices: {} calls to maintain, peak {} file calls, {} B, {} flush, {:?} | churn: {} cycles, {churn_bytes} B + {charged_padding} B padding, {amplification:.3} B/B, {churn_wall:?}",
        point.reads, strict.total(), churn.slices + initial.slices,
        churn.peak_calls.max(initial.peak_calls), churn.peak_bytes.max(initial.peak_bytes),
        churn.peak_flushes.max(initial.peak_flushes), churn.peak_time.max(initial.peak_time),
        churn.publications);
    let mut openings = Vec::new();
    for epoch in [1, 2] {
        let host = TestHost::with_disk(Files::from_image(run_image.clone()));
        let fresh = directory(host, defect);
        let counts = &fresh.host.counts;
        fresh.host.read_trace.replace(Some(Vec::new()));
        let open_time = Instant::now();
        let store = fresh.inner.open(dir, epoch).unwrap();
        let open_wall = open_time.elapsed();
        let open = counts.get();
        let mut run_reads = Vec::new();
        let mut replay_bytes = 0;
        for (file, offset, size) in fresh.host.read_trace.take().unwrap() {
            if file == run.number {
                run_reads.push((offset, size));
            } else if file == live {
                replay_bytes += size as u64;
            } else if file > 1 {
                return Err(OPEN);
            }
        }
        let publish = u64::from(epoch == 2);
        if run_reads != [(0, 16), (run.length - 32, 32), (index_at, index_len)]
            || replay_bytes > 2 * log_bytes
            || (open.lengths, open.writes, open.flushes) != (4, publish, 1 + publish)
            || open.written_bytes != publish * manifest::MAX_BYTES as u64
            || open.read_bytes > 264 + 48 + index_len as u64 + 2 * log_bytes
            || open.trims > 2
        {
            return Err(OPEN);
        }
        assert_eq!(store.get(&0u32.to_be_bytes()), Ok(Some(vec![42; 16])));
        assert_eq!(store.state.epoch, epoch);
        let memtable: usize = store
            .rows
            .map
            .iter()
            .map(|(key, value)| key.len() + value.as_ref().map_or(0, Vec::len))
            .sum();
        println!("{rows} rows | open epoch {epoch}: {} file calls, {} B read, {} B written, {} flushes, {open_wall:?} | logs: {log_bytes} B, memtable: {memtable} B",
            open.total(), open.read_bytes, open.written_bytes, open.flushes);
        openings.push((open.read_bytes, memtable));
    }
    assert_eq!(openings[0], openings[1]);
    Ok(())
}

#[test]
fn web_run_cost_law() {
    for rows in [1_000, 64_000] {
        law(rows, Defect::None).unwrap();
    }
}

#[test]
#[ignore = "large retained byte-store run"]
fn hourly_web_run_cost_law() {
    law(512_000, Defect::None).unwrap();
}

#[test]
fn seeded_excess_run_work() {
    for rows in [1_000, 64_000] {
        for (defect, expected) in [
            (Defect::ExtraPointBlock, POINT),
            (Defect::ExtraRangeBlock, RANGE),
            (Defect::BelowBoundMaintenance, COMMIT),
            (Defect::ExtraRunReadOnOpen, OPEN),
            (Defect::OversizeSlice, SLICE),
            (Defect::TwoFlushSlice, FLUSH),
            (Defect::ExtraTakeoverFlush, OPEN),
            (Defect::RewriteTooSoon, AMPLIFICATION),
        ] {
            let found = law(rows, defect);
            assert_eq!(found, Err(expected), "{rows} rows: {expected}");
            println!("{rows} rows: {expected}");
        }
    }
}
