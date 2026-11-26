use super::{churn::Volume, run_law, *};
use exact_store_api::{Bound, Range};
use std::time::Instant;

const DISJOINT: &str = "a range read the index of a run that starts above it";

fn law(rows: u32, defect: Defect) -> Result<(), &'static str> {
    let dir = Path::new("");
    let volume = Volume::new();
    let options = Options {
        freeze_bytes: 1,
        index_cache_bytes: 0,
        ..one_run()
    };
    let directory = WebDirectory::with_options(volume.clone(), options).unwrap();
    let mut store = directory.open(dir, 1).unwrap();
    for keys in [0..rows, rows..2 * rows] {
        store
            .commit(&run_law::batch(keys, 41), Durability::Strict)
            .unwrap();
        assert!(store.choose_job(Chosen::Flush(0)));
        run_law::Slices::default().drain(&volume, &mut store)?;
    }
    store.defect = defect;
    assert_eq!(store.runs.len(), 2);
    let disjoint = store.runs[0].file.number;
    assert!(store.runs[0].depth() > 1);
    let (first, last) = (run_law::key_bytes(0), run_law::key_bytes(2));
    for reverse in [false, true] {
        *volume.read_trace.borrow_mut() = Some(Vec::new());
        let mut count = 0;
        let time = Instant::now();
        store
            .range(
                Range {
                    lo: Bound::Included(&first),
                    hi: Bound::Included(&last),
                    limit: 3,
                    reverse,
                },
                &mut |key, value| {
                    assert_eq!(
                        key,
                        run_law::key_bytes(if reverse { 2 - count } else { count })
                    );
                    assert_eq!(value, &[41; 300]);
                    count += 1;
                    true
                },
            )
            .unwrap();
        assert_eq!(count, 3);
        let calls = volume.read_trace.borrow_mut().take().unwrap();
        println!(
            "{rows} rows per run, reverse {reverse}: {} reads, {:?}",
            calls.len(),
            time.elapsed()
        );
        if calls.iter().any(|&(file, _, _)| file == disjoint) {
            return Err(DISJOINT);
        }
    }
    Ok(())
}

#[test]
fn a_range_omits_runs_that_start_above_its_upper_bound() {
    for rows in [1024, 8192] {
        law(rows, Defect::None).unwrap();
    }
}

#[test]
fn seeded_in_range_consult_of_a_disjoint_run_is_refused() {
    for rows in [1024, 8192] {
        assert_eq!(law(rows, Defect::ScanEveryRun), Err(DISJOINT));
        println!("{rows} rows per run: {DISJOINT}");
    }
}

const COMPARES: &str = "the range compared the same inputs more than once per key";

fn overlapping(rows: u32, defect: Defect) -> Result<(), &'static str> {
    let dir = Path::new("");
    let volume = Volume::new();
    let options = Options {
        freeze_bytes: 1,
        ..one_run()
    };
    let directory = WebDirectory::with_options(volume.clone(), options).unwrap();
    let mut store = directory.open(dir, 1).unwrap();
    for value in [41, 42, 43] {
        store
            .commit(&run_law::batch(0..rows, value), Durability::Strict)
            .unwrap();
        assert!(store.choose_job(Chosen::Flush(0)));
        run_law::Slices::default().drain(&volume, &mut store)?;
    }
    assert_eq!(store.runs.len(), 3);
    store.defect = defect;
    let (first, last) = (run_law::key_bytes(0), run_law::key_bytes(10));
    for reverse in [false, true] {
        super::parts::compares();
        let time = Instant::now();
        let mut count = 0;
        store
            .range(
                Range {
                    lo: Bound::Included(&first),
                    hi: Bound::Included(&last),
                    limit: 11,
                    reverse,
                },
                &mut |key, value| {
                    assert_eq!(
                        key,
                        run_law::key_bytes(if reverse { 10 - count } else { count })
                    );
                    assert_eq!(value, &[43; 300]);
                    count += 1;
                    true
                },
            )
            .unwrap();
        assert_eq!(count, 11);
        // Each of the three blocks has eleven entries and one upper bound. Merging
        // needs two comparisons for each of the eleven distinct keys.
        let bound = 3 * 12 + 2 * 11;
        let compares = super::parts::compares();
        println!(
            "{rows} rows per run, reverse {reverse}: {compares}/{bound} comparisons, {:?}",
            time.elapsed()
        );
        if compares > bound {
            return Err(COMPARES);
        }
    }
    Ok(())
}

#[test]
fn a_range_compares_its_active_inputs_once_per_key() {
    for rows in [1024, 8192] {
        overlapping(rows, Defect::None).unwrap();
    }
}

#[test]
fn seeded_range_merge_repeats_comparisons() {
    for rows in [1024, 8192] {
        assert_eq!(overlapping(rows, Defect::CompareRangeTwice), Err(COMPARES));
        println!("{rows} rows per run: {COMPARES}");
    }
}
