use super::{churn::Volume, run_law, *};
use exact_store_api::{Bound, Range};

const GROWTH: &str = "a range allocated another buffer for each block";

fn law(rows: u32, defect: Defect) -> Result<(), &'static str> {
    let volume = Volume::new();
    let dir = Path::new("");
    let options = Options {
        freeze_bytes: 1,
        ..one_run()
    };
    let directory = WebDirectory::with_options(volume.clone(), options).unwrap();
    let mut store = directory.open(dir, 1).unwrap();
    store
        .commit(&run_law::batch(0..rows, 41), Durability::Strict)
        .unwrap();
    run_law::Slices::default().drain(&volume, &mut store)?;

    store.defect = defect;
    for reverse in [false, true] {
        let scan = || {
            let mut count = 0;
            store
                .range(
                    Range {
                        lo: Bound::Unbounded,
                        hi: Bound::Unbounded,
                        limit: rows as usize,
                        reverse,
                    },
                    &mut |key, value| {
                        let expected = if reverse { rows - 1 - count } else { count };
                        assert_eq!(key, run_law::key_bytes(expected));
                        assert_eq!(value, &[41; 300]);
                        count += 1;
                        true
                    },
                )
                .unwrap();
            assert_eq!(count, rows);
        };
        scan();
        let ((), allocated, time) = crate::measure::measured(0, scan);
        println!(
            "{rows} rows, reverse {reverse}: {} allocations, {time:?}",
            allocated.calls
        );
        // After warming the index, each of the one run's two buffers grows at most
        // once for its bytes and three times for up to eleven entry locations.
        if allocated.calls > 4 {
            return Err(GROWTH);
        }
    }
    Ok(())
}

#[test]
fn ranges_reuse_their_block_buffers() {
    for rows in [512, 4096] {
        law(rows, Defect::None).unwrap();
    }
}

#[test]
fn seeded_range_buffer_per_block_exceeds_the_allocation_law() {
    for rows in [512, 4096] {
        assert_eq!(law(rows, Defect::AllocateBlockPerStep), Err(GROWTH));
    }
}
