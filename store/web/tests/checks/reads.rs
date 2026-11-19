use super::*;
use exact_store_api::{Bound, Operation};
use std::ops::RangeBounds;

fn put(key: u8, value: u8) -> Operation {
    Operation::Put(vec![key], vec![value; 30])
}

fn strict(store: &mut WebStore<CountedFiles>, edits: impl IntoIterator<Item = Operation>) {
    store
        .commit(&Batch::new(edits).unwrap(), Durability::Strict)
        .unwrap();
}

fn serve(store: &WebStore<CountedFiles>, disk: &Files) {
    for &file in store.needed() {
        if !disk.present().contains(&file) {
            disk.create(file).unwrap();
        }
    }
    for &file in store.finished() {
        if disk.present().contains(&file) {
            disk.remove(file).unwrap();
        }
    }
}

fn drain(store: &mut WebStore<CountedFiles>, disk: &Files) {
    for _ in 0..64 {
        serve(store, disk);
        if !store.maintain().unwrap() {
            serve(store, disk);
            return;
        }
    }
    panic!("rewrite did not settle");
}

fn read_layers(defect: Defect) -> Result<(), &'static str> {
    let dir = Path::new("");
    let mut directory = directory(TestHost::default(), defect);
    directory.inner.options.rewrite_floor = 80;
    directory.inner.options.slice_bytes = 184;
    let disk = directory.prepare(dir);
    let mut store = directory.inner.open(dir, 1).unwrap();
    strict(&mut store, [put(1, 10), put(2, 20), put(3, 30), put(4, 40)]);
    drain(&mut store, &disk);

    strict(
        &mut store,
        [
            Operation::Delete(vec![2]),
            Operation::Delete(vec![3]),
            put(5, 50),
        ],
    );
    serve(&store, &disk);
    for _ in 0..4 {
        assert_eq!(store.maintain(), Ok(true));
        if store.state.frozen.is_some() {
            break;
        }
    }
    assert!(store.state.frozen.is_some() && store.state.runs[0].is_some());
    strict(
        &mut store,
        [put(3, 31), Operation::Delete(vec![4]), put(6, 60)],
    );

    let expected = [(1, 10), (3, 31), (5, 50), (6, 60)];
    for stage in ["frozen", "reopened", "published"] {
        if stage == "reopened" {
            directory.close(store).unwrap();
            store = directory.open(dir, 1).unwrap();
        } else if stage == "published" {
            drain(&mut store, &disk);
        }
        if store.get(&[5]) != Ok(Some(vec![50; 30])) {
            return Err("get lost a key in the frozen memtable");
        }
        assert_eq!(store.get(&[2]), Ok(None), "{stage}");
        assert_eq!(store.get(&[4]), Ok(None), "{stage}");
        assert_eq!(
            store.get_many(&[&[6], &[2], &[5], &[1], &[4], &[3], &[6]]),
            Ok(
                [Some(60), None, Some(50), Some(10), None, Some(31), Some(60)]
                    .map(|value| value.map(|byte| vec![byte; 30]))
                    .to_vec()
            ),
            "{stage}"
        );
        let lo = [1];
        let hi = [5];
        for lower in [
            Bound::Unbounded,
            Bound::Included(lo.as_slice()),
            Bound::Excluded(lo.as_slice()),
        ] {
            for upper in [
                Bound::Unbounded,
                Bound::Included(hi.as_slice()),
                Bound::Excluded(hi.as_slice()),
            ] {
                for reverse in [false, true] {
                    for limit in [0, 1, 3, usize::MAX] {
                        let mut want: Vec<_> = expected
                            .into_iter()
                            .filter(|(key, _)| (lower, upper).contains(&[(*key)].as_slice()))
                            .collect();
                        if reverse {
                            want.reverse();
                        }
                        want.truncate(limit);
                        let mut got = Vec::new();
                        store
                            .range(
                                Range {
                                    lo: lower,
                                    hi: upper,
                                    limit,
                                    reverse,
                                },
                                &mut |key, value| {
                                    assert_eq!(store.get(key), Ok(Some(value.to_vec())), "{stage}");
                                    assert_eq!(
                                        store.get_many(&[&[1], &[2]]),
                                        Ok(vec![Some(vec![10; 30]), None])
                                    );
                                    assert!(store.space().is_ok());
                                    let mut nested = 0;
                                    store
                                        .range(Range { limit: 1, ..ALL }, &mut |_, _| {
                                            nested += 1;
                                            false
                                        })
                                        .unwrap();
                                    assert_eq!(nested, 1);
                                    got.push((key[0], value[0]));
                                    true
                                },
                            )
                            .unwrap();
                        assert_eq!(got, want, "{stage}: {lower:?} {upper:?} {reverse} {limit}");
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn reads_merge_three_sources_and_can_reenter_the_same_handle() {
    read_layers(Defect::None).unwrap();
}

#[test]
fn seeded_skipped_frozen_memtable() {
    assert_eq!(
        read_layers(Defect::SkipFrozen),
        Err("get lost a key in the frozen memtable")
    );
}

thread_local! {
    static COMPARISONS: Cell<u64> = const { Cell::new(0) };
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Counted(u32);

impl Ord for Counted {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        COMPARISONS.set(COMPARISONS.get() + 1);
        self.0.cmp(&other.0)
    }
}

impl PartialOrd for Counted {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

const UNSORTED: &str = "the batch's requests were not put in order";
const SORT_WORK: &str = "ordering a batch compared more than 3 n log2(n) times";

// For n requests the order costs at most 3 n log2(n) comparisons and no allocation.
fn sort_law(count: u32, sorter: fn(&mut [Counted])) -> Result<u64, &'static str> {
    let mut items: Vec<_> = (0..count)
        .map(|index| Counted(index.wrapping_mul(2_654_435_761) % (count / 2)))
        .collect();
    let mut expected: Vec<_> = items.iter().map(|item| item.0).collect();
    expected.sort_unstable();
    COMPARISONS.set(0);
    let ((), allocation, time) = crate::measure::measured(0, || sorter(&mut items));
    let comparisons = COMPARISONS.get();
    println!("{count} requests ordered in {comparisons} comparisons, {time:?}");
    assert_eq!(allocation.calls, 0);
    if items.iter().map(|item| item.0).ne(expected) {
        return Err(UNSORTED);
    }
    if comparisons > 3 * u64::from(count) * u64::from(count.ilog2()) {
        return Err(SORT_WORK);
    }
    Ok(comparisons)
}

#[test]
fn a_batch_is_ordered_within_its_comparison_bound() {
    for count in [64, 512, 4096] {
        sort_law(count, crate::reads::sort).unwrap();
    }
}

#[test]
fn seeded_batch_orders_are_refused() {
    fn quadratic(items: &mut [Counted]) {
        for start in 0..items.len() {
            for other in start + 1..items.len() {
                if items[other] < items[start] {
                    items.swap(start, other);
                }
            }
        }
    }
    for count in [64, 512] {
        assert_eq!(sort_law(count, |_| {}), Err(UNSORTED));
        assert_eq!(sort_law(count, quadratic), Err(SORT_WORK));
    }
}
