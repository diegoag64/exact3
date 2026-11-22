//! The laws of a run's index (LLP 1172.026.004 §5): what an open reads and holds at any
//! size, and what a read through the tree of pages reads.
use super::run_law::{batch, key_bytes, Slices};
use super::{churn::Volume, *};

const OPEN: &str = "opening a run did not cost the same at every size";
const TABLES: &str = "an open of a log with no record built a replay's checksum tables";

/// A settled store of `rows` rows of 40-byte keys and 300-byte values in one run.
pub(super) fn settled(rows: u32, options: Options) -> (Volume, FileNumber) {
    written(rows, options, Defect::None).unwrap()
}

fn written(
    rows: u32,
    options: Options,
    defect: Defect,
) -> Result<(Volume, FileNumber), &'static str> {
    let volume = Volume::new();
    let mut directory = WebDirectory::with_options(volume.clone(), options).unwrap();
    directory.defect = defect;
    let mut store = directory.open(Path::new(""), 1).unwrap();
    for start in (0..rows).step_by(1024) {
        let puts = batch(start..rows.min(start + 1024), 41);
        store.commit(&puts, Durability::Relaxed).unwrap();
    }
    store.commit(&Batch::default(), Durability::Strict).unwrap();
    let mut slices = Slices::default();
    slices.drain(&volume, &mut store)?;
    assert_eq!(slices.publications, 1);
    let run = store.state.runs[0].unwrap().number;
    Ok((volume, run))
}

pub(super) fn options() -> Options {
    Options {
        freeze_bytes: 0,
        ..one_run()
    }
}

/// What opening the run of a settled store reads from it, allocates and holds, and the
/// most it holds at one time. The settled store's live log holds no record.
fn open_cost(rows: u32, defect: Defect) -> (usize, u64, usize, isize, isize) {
    let (volume, run) = settled(rows, options());
    let mut directory = WebDirectory::with_options(volume.clone(), options()).unwrap();
    directory.defect = defect;
    volume.read_trace.replace(Some(Vec::new()));
    let (store, allocation, time) =
        crate::measure::measured(0, || directory.open(Path::new(""), 1).unwrap());
    let reads: Vec<_> = volume.read_trace.take().unwrap();
    let reads: Vec<_> = reads.into_iter().filter(|read| read.0 == run).collect();
    let bytes = reads.iter().map(|read| read.2 as u64).sum();
    println!(
        "{rows} rows | open: {} run reads, {bytes} B, {} allocations, {} B held, {} B at most, {time:?}",
        reads.len(),
        allocation.calls,
        allocation.bytes,
        allocation.peak
    );
    assert_eq!(store.get(&key_bytes(rows - 1)), Ok(Some(vec![41; 300])));
    assert_eq!((store.log.end, store.log.record_bytes), (format::UNIT, 0));
    (
        reads.len(),
        bytes,
        allocation.calls,
        allocation.bytes,
        allocation.peak,
    )
}

fn open_law(sizes: &[u32], defect: Defect) -> Result<(), &'static str> {
    let costs: Vec<_> = sizes.iter().map(|&rows| open_cost(rows, defect)).collect();
    for &(reads, bytes, allocations, held, most) in &costs {
        if reads != 3 || bytes > 4_200 || held > 8_192 {
            return Err(OPEN);
        }
        // A log that holds no record is replayed with no table: the sixteen are 16,384
        // bytes, and the open holds under half of that at any one time, in seven allocations.
        if allocations > 7 || most > 8_192 {
            return Err(TABLES);
        }
    }
    if costs
        .iter()
        .any(|cost| (cost.0, cost.2) != (costs[0].0, costs[0].2))
    {
        return Err(OPEN);
    }
    Ok(())
}

/// Opening a run reads its header, footer and root: three reads and at most 4,200 bytes,
/// a fixed number of allocations and at most two pages held, at any size.
#[test]
fn opening_a_run_costs_the_same_at_every_size() {
    open_law(&[1_000, 8_000], Defect::None).unwrap();
}

#[test]
fn seeded_open_that_builds_tables_for_no_record_is_refused() {
    assert_eq!(open_law(&[1_000, 8_000], Defect::EagerTables), Err(TABLES));
}

#[test]
#[ignore = "hourly: the seeded open that builds tables, through 64,000 rows"]
fn hourly_seeded_open_that_builds_tables_for_no_record_is_refused() {
    assert_eq!(open_law(&[1_000, 64_000], Defect::EagerTables), Err(TABLES));
}

#[test]
#[ignore = "large retained byte-store run"]
fn hourly_opening_a_run_costs_the_same_at_every_size() {
    open_law(&[1_000, 64_000, 512_000, 1_000_000], Defect::None).unwrap();
}

const READ: &str = "a read through the tree read a page or a block it need not";
const MEMORY: &str = "a run held more index pages than its cache's bound";
/// What each damaged page of `page_law` answers when its check is missing.
const PAGES: [&str; 3] = [
    "a page with a wrong checksum answered a read",
    "a page whose first key is not its separator answered a read",
    "a page with a key outside its bracket answered a read",
];

/// The pages and blocks one operation read from the run, and whether any was read twice.
fn traced(
    volume: &Volume,
    run: FileNumber,
    index_at: u64,
    operation: impl FnOnce(),
) -> (u64, u64, bool) {
    volume.read_trace.replace(Some(Vec::new()));
    operation();
    let reads = volume.read_trace.take().unwrap();
    assert!(reads.iter().all(|read| read.0 == run));
    let mut offsets: Vec<_> = reads.iter().map(|read| read.1).collect();
    offsets.sort_unstable();
    let twice = offsets.windows(2).any(|pair| pair[0] == pair[1]);
    let pages = offsets.iter().filter(|&&at| at >= index_at).count() as u64;
    (pages, offsets.len() as u64 - pages, twice)
}

/// The pages below the root of a run of `blocks` blocks under these 40-byte keys, and its
/// depth: 58 leaf entries of 70 bytes to a page, and 70 entries of 58 bytes above.
fn shape(blocks: u64) -> (u64, usize) {
    let (mut level, mut pages, mut depth) = (blocks.div_ceil(58), 0, 1);
    while level > 1 {
        pages += level;
        level = level.div_ceil(70);
        depth += 1;
    }
    (pages, depth)
}

/// The read law (LLP 1172.026.004 §5) on one run under one bound of the cache.
fn read_law(
    rows: u32,
    image: &Volume,
    run: FileNumber,
    cache: usize,
    defect: Defect,
) -> Result<(), &'static str> {
    let volume = Volume::from_files(image.bytes.borrow().clone());
    let options = Options {
        index_cache_bytes: cache,
        ..options()
    };
    let mut directory = WebDirectory::with_options(volume.clone(), options).unwrap();
    directory.defect = defect;
    let store = directory.open(Path::new(""), 1).unwrap();
    let held = store.runs.first().unwrap();
    let index_at = 16 + held.data_bytes();
    let blocks = u64::from(rows).div_ceil(11);
    let (pages, depth) = shape(blocks);
    assert_eq!(held.depth(), depth);
    let below = depth as u64 - 1;
    let whole = cache == Options::default().index_cache_bytes;
    let read = |operation: &mut dyn FnMut()| traced(&volume, run, index_at, operation);
    let get = |row: u32| assert_eq!(store.get(&key_bytes(row)), Ok(Some(vec![41; 300])));

    // A get that reaches the run reads one block and the pages from the root down to it.
    let cold = read(&mut || get(rows / 2));
    let warm = read(&mut || get(rows / 2));
    let miss = read(&mut || assert_eq!(store.get(&[0]), Ok(None)));
    // The default holds every page of these runs, so the second get reads its block alone.
    if cold != (below, 1, false)
        || (warm.0 > below, warm.1, warm.2) != (false, 1, false)
        || (whole && warm.0 != 0)
        || (cache == 0 && warm.0 != below)
        || miss != (0, 0, false)
    {
        println!("{rows} rows, cache {cache}: get read {cold:?} cold and {warm:?} warm");
        return Err(READ);
    }
    // A batched get reads each block and each page its keys reach once: here six blocks
    // under one leaf page, and then keys across the whole run.
    let near: Vec<_> = (0..64u32)
        .map(|i| key_bytes(rows / 4 * 3 / 638 * 638 + i * 31 % 66))
        .collect();
    let near: Vec<_> = near.iter().map(|key| key.as_slice()).collect();
    let together =
        read(&mut || assert!(store.get_many(&near).unwrap().iter().all(Option::is_some)));
    let far: Vec<_> = (0..64u32)
        .map(|i| key_bytes(i.wrapping_mul(2_654_435_761) % rows))
        .collect();
    let mut reached: Vec<_> = far
        .iter()
        .map(|key| u32::from_be_bytes(key[..4].try_into().unwrap()) / 11)
        .collect();
    reached.sort_unstable();
    reached.dedup();
    let far: Vec<_> = far.iter().map(|key| key.as_slice()).collect();
    let apart = read(&mut || assert!(store.get_many(&far).unwrap().iter().all(Option::is_some)));
    if together.1 != 6
        || together.0 > below
        || together.2
        || apart.1 != reached.len() as u64
        || apart.0 > below * apart.1
        || apart.2
        || (cache == 0 && together.0 != below)
    {
        println!("{rows} rows, cache {cache}: batches read {together:?} and {apart:?}");
        return Err(READ);
    }
    // A range reads each block and page it passes once: 50 rows pass at most six blocks
    // and two leaf pages, and a range of every row passes every block and every page.
    let low = key_bytes(rows / 3);
    let mut windows = Vec::new();
    for reverse in [false, true] {
        let (range, mut seen) = (
            Range {
                lo: exact_store_api::Bound::Included(&low),
                limit: 50,
                reverse,
                ..ALL
            },
            0,
        );
        windows.push(read(&mut || {
            store
                .range(range, &mut |_, _| {
                    seen += 1;
                    true
                })
                .unwrap()
        }));
        assert_eq!(seen, 50);
    }
    let mut seen = 0u32;
    let all = read(&mut || {
        store
            .range(ALL, &mut |_, _| {
                seen += 1;
                true
            })
            .unwrap()
    });
    assert_eq!(seen, rows);
    if windows[0].1 > 6
        || windows[0].0 > 2 * below
        || windows[0].2
        || all.1 != blocks
        || all.0 > pages
        || all.2
        || (cache == 0 && all.0 != pages)
    {
        println!(
            "{rows} rows, cache {cache}: ranges read {windows:?} and {all:?} of {pages} pages"
        );
        return Err(READ);
    }
    // After 10,000 scattered gets a run holds its root and at most the bound in pages.
    let root = held.held().0;
    let store = directory.open(Path::new(""), 2).unwrap();
    let held = store.runs.first().unwrap();
    let ((), grown, _) = crate::measure::measured(0, || {
        for index in 0..10_000u32 {
            let row = index.wrapping_mul(2_654_435_761) % rows;
            assert!(store.get(&key_bytes(row)).unwrap().is_some());
        }
    });
    let (_, cached) = held.held();
    println!(
        "{rows} rows, depth {depth}, cache {cache} B | get: {} pages cold, {} warm | 64 keys in 6 blocks: {} pages | 64 scattered keys: {} pages, {} blocks | 50 rows: {:?} | all rows: {} pages, {} blocks | held after 10,000 gets: root {root} B, pages {cached} B, {} B allocated",
        cold.0, warm.0, together.0, apart.0, apart.1, windows, all.0, all.1, grown.bytes
    );
    // The table that finds a page holds at most 40 bytes for it, a vector may hold twice
    // what it uses, and a page's allocation has a header of 16.
    if cached > cache || grown.bytes > (cache + cache / 32 + 512) as isize {
        return Err(MEMORY);
    }
    Ok(())
}

fn read_laws(sizes: &[u32], defect: Defect) -> Result<(), &'static str> {
    for &rows in sizes {
        let (image, run) = settled(rows, options());
        for cache in [Options::default().index_cache_bytes, 2 * 4096, 4096, 0] {
            read_law(rows, &image, run, cache, defect)?;
        }
    }
    Ok(())
}

/// A get reads one block and at most depth − 1 pages, a batch and a range read each page
/// and block once, and a run holds its root and at most its cache's bound, with the cache
/// at its default, bounded to two pages and to one, and absent.
#[test]
#[ignore = "hourly: reads through a tree of 64,000 rows"]
fn a_read_through_the_tree_reads_each_page_and_block_once() {
    read_laws(&[1_000, 64_000], Defect::None).unwrap();
}

#[test]
#[ignore = "large retained byte-store run"]
fn hourly_a_read_through_the_tree_reads_each_page_and_block_once() {
    read_laws(&[512_000, 1_000_000], Defect::None).unwrap();
}

/// The read law where a page holds three entries: 2,000 rows under keys of 1,024 bytes
/// are 667 blocks under 223, 75, 25, 9 and 3 pages and a root, six levels. With no
/// cache, a get reads the five pages of its path and its block, and a range or a batch
/// reads each page and block it reaches once.
fn deep_law(defect: Defect) -> Result<(), &'static str> {
    const ROWS: u32 = 2_000;
    let key = |row: u32| {
        let mut key = vec![b'k'; 1_024];
        key[..4].copy_from_slice(&row.to_be_bytes());
        key
    };
    let bare = Options {
        index_cache_bytes: 0,
        ..options()
    };
    let volume = Volume::new();
    let mut directory = WebDirectory::with_options(volume.clone(), bare).unwrap();
    let mut store = directory.open(Path::new(""), 1).unwrap();
    for start in (0..ROWS).step_by(100) {
        let puts = (start..start + 100)
            .map(|row| exact_store_api::Operation::Put(key(row), vec![row as u8; 300]));
        let puts = Batch::new(puts).unwrap();
        store.commit(&puts, Durability::Relaxed).unwrap();
    }
    store.commit(&Batch::default(), Durability::Strict).unwrap();
    Slices::default().drain(&volume, &mut store)?;
    let run = store.state.runs[0].unwrap().number;
    drop(store);
    directory.defect = defect;
    let store = directory.open(Path::new(""), 2).unwrap();
    let held = store.runs.first().unwrap();
    let index_at = held.data_bytes() + 16;
    assert_eq!(held.depth(), 6);
    let pages = 223 + 75 + 25 + 9 + 3;
    let get = traced(&volume, run, index_at, || {
        assert_eq!(store.get(&key(1_234)), Ok(Some(vec![210; 300])));
        assert_eq!(store.get(&key(ROWS)), Ok(None));
    });
    let mut ranges = Vec::new();
    for reverse in [false, true] {
        let mut seen = Vec::new();
        ranges.push(traced(&volume, run, index_at, || {
            let range = Range { reverse, ..ALL };
            let visit = &mut |key: &[u8], value: &[u8]| {
                seen.push((key[..4].to_vec(), value[0]));
                true
            };
            store.range(range, visit).unwrap();
        }));
        if reverse {
            seen.reverse();
        }
        let rows = (0..ROWS).map(|row| (row.to_be_bytes().to_vec(), row as u8));
        assert!(seen.into_iter().eq(rows), "a range over the deep run");
    }
    // Sixty-four keys 31 rows apart, asked from the highest down, each in its own block.
    let asked: Vec<_> = (0..64).rev().map(|n| key(n * 31)).collect();
    let keys: Vec<&[u8]> = asked.iter().map(Vec::as_slice).collect();
    let many = traced(&volume, run, index_at, || {
        let answers = store.get_many(&keys).unwrap();
        let wanted = (0..64u32).rev().map(|n| Some(vec![(n * 31) as u8; 300]));
        assert!(answers.into_iter().eq(wanted), "a batch over the deep run");
    });
    println!("2000 rows of 1,024-byte keys, depth 6, no cache | two gets: {get:?} | ranges: {ranges:?} | 64 keys: {many:?}");
    let whole = (pages, 667, false);
    // The second get's key is above every key: its block's filter answers, and no block is read.
    if get != (10, 1, false)
        || ranges != [whole, whole]
        || many.0 > 64 * 5
        || many.1 != 64
        || many.2
    {
        return Err(READ);
    }
    Ok(())
}

#[test]
fn a_read_through_a_tree_of_six_levels_reads_each_page_and_block_once() {
    assert_eq!(deep_law(Defect::None), Ok(()));
    assert_eq!(deep_law(Defect::PageTwice), Err(READ));
}

#[test]
#[ignore = "hourly: seeded tree work through 64,000 rows"]
fn seeded_excess_tree_work_is_refused() {
    assert_eq!(
        open_law(&[1_000, 64_000], Defect::ExtraRunReadOnOpen),
        Err(OPEN)
    );
    assert_eq!(read_laws(&[1_000], Defect::PageTwice), Err(READ));
    assert_eq!(read_laws(&[1_000], Defect::UnboundedCache), Err(MEMORY));
    // A level of the index is written within the slice, as the blocks are.
    let slices = Options {
        slice_bytes: 1_024,
        ..options()
    };
    assert!(written(1_000, slices, Defect::None).is_ok());
    let found = written(1_000, slices, Defect::LevelInOneCall).map(drop);
    assert_eq!(found, Err(super::run_law::SLICE));
}

/// A run of two leaf pages under a root, and what its files are after `edit` changes a
/// leaf page's entries: every checksum above the page is made right again, so only the
/// page's own rules can refuse it.
fn shaped(seal: bool, edit: impl FnOnce(&mut [u8], &mut [u8])) -> Volume {
    use format::{checksum, u32_at, u64_at};
    let (volume, run) = settled(1_000, options());
    let mut files = volume.bytes.borrow().clone();
    let mut bytes = files[&run].clone();
    let footer = bytes.len() - 40;
    let root = footer - u16::from_le_bytes([bytes[footer + 4], bytes[footer + 5]]) as usize;
    // The root's two entries: a key length, an offset, a length, a checksum and a 40-byte key.
    assert_eq!(footer - root, 2 * 58 + 4);
    let page = |entry: usize| {
        let at = u64_at(&bytes, root + 58 * entry + 2).unwrap() as usize;
        at..at + u32_at(&bytes, root + 58 * entry + 10).unwrap() as usize - 4
    };
    let (first, second) = (page(0), page(1));
    let (low, high) = bytes.split_at_mut(second.start);
    edit(&mut low[first.clone()], &mut high[..second.len()]);
    if seal {
        fn put(bytes: &mut [u8], at: usize, covered: std::ops::Range<usize>) -> [u8; 4] {
            let sum = checksum(&[&bytes[covered]]).to_le_bytes();
            bytes[at..at + 4].copy_from_slice(&sum);
            sum
        }
        for (entry, page) in [first, second].into_iter().enumerate() {
            let sum = put(&mut bytes, page.end, page.clone());
            bytes[root + 58 * entry + 14..][..4].copy_from_slice(&sum);
        }
        let sum = put(&mut bytes, footer - 4, root..footer - 4);
        bytes[footer + 8..footer + 12].copy_from_slice(&sum);
        let sum = put(&mut bytes, footer + 36, footer..footer + 36);
        for slot in [0, 1] {
            let slot = files.get_mut(&slot).unwrap();
            // The slot lists this one run: its number, length and footer checksum from 40.
            if (u32_at(slot, 36), u32_at(slot, 40)) == (Some(1), Some(run)) {
                slot[52..56].copy_from_slice(&sum);
                let end = 68 + 4 * u32_at(slot, 56).unwrap() as usize;
                let sum = checksum(&[&slot[..end]]).to_le_bytes();
                slot[end..end + 4].copy_from_slice(&sum);
            }
        }
    }
    files.insert(run, bytes);
    Volume::from_files(files)
}

/// What a get of `row` answers from a store over these files.
fn answer(volume: &Volume, defect: Defect, row: u32) -> Result<bool, Refusal> {
    let mut directory = WebDirectory::with_options(volume.clone(), options()).unwrap();
    directory.defect = defect;
    let store = directory.open(Path::new(""), 1)?;
    store.get(&key_bytes(row)).map(|value| value.is_some())
}

/// A page is refused by the reads that reach it and by no other, for a wrong checksum, a
/// first key that is not its parent's separator and a key outside its parent's bracket.
fn page_law(defect: Defect) -> Result<(), &'static str> {
    // The first page names blocks 0 to 57, whose rows are 0 to 637, and the second the rest.
    let cases = [
        // One bit of the first page's last key, under checksums that no longer hold.
        (
            shaped(false, |first, _| *first.last_mut().unwrap() ^= 1),
            630,
            999,
            "run index page checksum failed",
        ),
        // The second page names the first page's first blocks.
        (
            shaped(true, |first, second| {
                second.copy_from_slice(&first[..second.len()])
            }),
            999,
            0,
            "run index page failed validation",
        ),
        // The first page's last key is at the second page's separator.
        (
            shaped(true, |first, second| {
                let (at, key) = (first.len() - 40, &second[30..70]);
                first[at..].copy_from_slice(key);
            }),
            633,
            999,
            "run index page failed validation",
        ),
    ];
    for ((volume, reaches, elsewhere, reason), unchecked) in cases.into_iter().zip(PAGES) {
        let found = answer(&volume, defect, reaches);
        println!("a get that reaches the page: {found:?}");
        if found != Err(Refusal::CannotRecover(reason.into())) {
            return Err(unchecked);
        }
        assert_eq!(answer(&volume, defect, elsewhere), Ok(true));
        let store = WebDirectory::with_options(volume, options())
            .unwrap()
            .open(Path::new(""), 1)
            .unwrap();
        let across = store.range(ALL, &mut |_, _| true);
        assert_eq!(across, Err(Refusal::CannotRecover(reason.into())));
    }
    Ok(())
}

#[test]
fn a_damaged_page_refuses_the_reads_that_reach_it_and_no_other() {
    page_law(Defect::None).unwrap();
}

#[test]
fn seeded_pages_accepted_without_their_checks_are_refused() {
    let seeds = [
        Defect::UncheckedPage,
        Defect::LooseSeparator,
        Defect::LooseBracket,
    ];
    for (defect, unchecked) in seeds.into_iter().zip(PAGES) {
        assert_eq!(page_law(defect), Err(unchecked));
    }
}

/// A reading, not a requirement: what a rewrite writes and what reads cost, as counts and
/// times, for the report of costs at each size.
/// The depth and the root's length of the index the writer makes for `rows` rows under
/// keys of `key` bytes with values of `value`, the blocks themselves dropped.
fn shape_written(rows: u32, key: usize, value: usize) -> (usize, usize, u64) {
    let mut tree = crate::run::Tree::default();
    let (mut at, mut blocks) = (16u64, 0u64);
    let mut block = crate::run::BlockBuilder::default();
    let mut name = vec![b'k'; key];
    let value = vec![0; value];
    for row in 0..rows {
        name[..4].copy_from_slice(&row.to_be_bytes());
        if !block.fits(&name, Some(&value)) {
            at += std::mem::take(&mut block)
                .finish(at, &mut tree, None)
                .unwrap()
                .len() as u64;
            blocks += 1;
        }
        block.push(&name, Some(&value), None, None);
    }
    at += block.finish(at, &mut tree, None).unwrap().len() as u64;
    while let Some(page) = tree.page(at) {
        assert!(
            page.len() <= 4_096 || tree.index_at == at,
            "a page above 4,096 bytes"
        );
        at += page.len() as u64;
    }
    let (footer, _) = tree.footer(at, (rows.into(), 0), key, 1).unwrap();
    let word = |at: usize| usize::from(u16::from_le_bytes([footer[at], footer[at + 1]]));
    (word(6), word(4), blocks + 1)
}

/// LLP 1172.026.004.000 §7, "The tree's shape": the figures the text gives are what the
/// writer writes.
#[test]
fn the_writer_makes_the_shapes_the_text_states() {
    assert_eq!(shape_written(1_000, 40, 300), (2, 120, 91));
    assert_eq!(shape_written(64_000, 40, 300), (3, 120, 5_819));
    assert_eq!(shape_written(28, 1_024, 1), (3, 2_088, 10));
}

#[test]
#[ignore = "large retained byte-store run"]
fn hourly_the_writer_makes_the_shapes_the_text_states() {
    for (rows, key, value, want) in [
        (512_000, 40, 300, (3, 700, 46_546)),
        (1_000_000, 40, 300, (3, 1_338, 90_910)),
        (1_000_000, 1_024, 300, (12, 2_088, 333_334)),
    ] {
        let found = shape_written(rows, key, value);
        println!(
            "{rows} rows, {key}-byte keys: {} blocks, depth {}, root {} B",
            found.2, found.0, found.1
        );
        assert_eq!(found, want);
    }
}

#[test]
#[ignore = "prints the costs of a run at 64,000 and 512,000 rows"]
fn reading_of_run_costs() {
    use std::time::Instant;
    for rows in [64_000u32, 512_000] {
        let volume = Volume::new();
        let directory = WebDirectory::with_options(volume.clone(), options()).unwrap();
        let mut store = directory.open(Path::new(""), 1).unwrap();
        for start in (0..rows).step_by(1024) {
            let puts = batch(start..rows.min(start + 1024), 41);
            store.commit(&puts, Durability::Relaxed).unwrap();
        }
        store.commit(&Batch::default(), Durability::Strict).unwrap();
        volume.counts.set(Calls::default());
        let time = Instant::now();
        Slices::default().drain(&volume, &mut store).unwrap();
        let rewrite = volume.counts.get();
        let run = store.state.runs[0].unwrap();
        println!(
            "{rows} rows | rewrite: {} B written in {} writes, {} file calls, {} flushes, run {} B, {:?}",
            rewrite.written_bytes,
            rewrite.writes,
            rewrite.total(),
            rewrite.flushes,
            run.length,
            time.elapsed()
        );
        drop(store);
        let median = |mut times: Vec<std::time::Duration>| {
            times.sort();
            times[times.len() / 2]
        };
        let (mut opens, mut colds, mut cold_counts) = (Vec::new(), Vec::new(), Calls::default());
        for round in 0..21u32 {
            let time = Instant::now();
            let store = directory.open(Path::new(""), 1).unwrap();
            opens.push(time.elapsed());
            let key = key_bytes((round * 7919 + rows / 2) % rows);
            volume.counts.set(Calls::default());
            let time = Instant::now();
            assert!(store.get(&key).unwrap().is_some());
            colds.push(time.elapsed());
            cold_counts = volume.counts.get();
        }
        let store = directory.open(Path::new(""), 1).unwrap();
        let scattered = |index: u32| key_bytes(index.wrapping_mul(2_654_435_761) % rows);
        for index in 0..10_000 {
            assert!(store.get(&scattered(index)).unwrap().is_some());
        }
        volume.counts.set(Calls::default());
        let time = Instant::now();
        for index in 0..10_000 {
            assert!(store.get(&scattered(index)).unwrap().is_some());
        }
        let warm = time.elapsed() / 10_000;
        let warm_counts = volume.counts.get();
        let mut ranges = Vec::new();
        let (mut range_counts, mut range_reads) = (Calls::default(), 0);
        for round in 0..201u32 {
            let low = key_bytes(round.wrapping_mul(2_654_435_761) % (rows - 100));
            volume.counts.set(Calls::default());
            let time = Instant::now();
            let mut seen = 0;
            let range = Range {
                lo: exact_store_api::Bound::Included(&low),
                limit: 50,
                ..ALL
            };
            store
                .range(range, &mut |_, _| {
                    seen += 1;
                    true
                })
                .unwrap();
            ranges.push(time.elapsed());
            assert_eq!(seen, 50);
            range_counts = volume.counts.get();
            range_reads += range_counts.reads;
        }
        println!(
            "{rows} rows | open {:?} | cold get: {} reads, {} B, {:?} | warm get: {:.2} reads, {} B per get, {warm:?} | 50-row range: {} reads, {} B, {:?}, {:.2} reads at the mean",
            median(opens),
            cold_counts.reads,
            cold_counts.read_bytes,
            median(colds),
            warm_counts.reads as f64 / 10_000.0,
            warm_counts.read_bytes / 10_000,
            range_counts.reads,
            range_counts.read_bytes,
            median(ranges),
            range_reads as f64 / 201.0
        );
    }
}

const VICTIM: &str = "the cache took more steps to choose its drops than its pages put and found";

/// The law of the cache's choice (W10). The variables are the pages a workload puts in
/// the cache, P, and the page lookups it makes, L, each a put or a find. The counted work
/// is the steps the cache takes over its pages to choose what it drops. Each step drops a
/// page or clears a mark that a put or a find set, so the steps are at most P + L at any
/// bound: here under bounds of 2 and of 16 pages of the 26 leaf pages of 16,000 rows, for
/// four walks of the leaf pages in turn, which miss each time, and 500 scattered gets.
/// Returns the steps and P + L under each bound.
fn victim_law(defect: Defect) -> Result<[(u64, u64); 2], &'static str> {
    let rows = 16_000u32;
    let (volume, run) = settled(rows, options());
    let mut counts = [(0, 0); 2];
    for (count, pages) in counts.iter_mut().zip([2, 16]) {
        let options = Options {
            index_cache_bytes: pages * 4_064,
            ..options()
        };
        let mut directory = WebDirectory::with_options(volume.clone(), options).unwrap();
        directory.defect = defect;
        let store = directory.open(Path::new(""), 1).unwrap();
        let index_at = store.runs[0].data_bytes() + 16;
        assert_eq!(store.runs[0].depth(), 2);
        let walked = (0..4).flat_map(|_| (0..rows).step_by(638));
        let scattered = (0..500u32).map(|index| index.wrapping_mul(2_654_435_761) % rows);
        let keys: Vec<_> = walked.chain(scattered).collect();
        let (put, _, _) = traced(&volume, run, index_at, || {
            for &row in &keys {
                assert!(store.get(&key_bytes(row)).unwrap().is_some());
            }
        });
        assert!(put >= 4 * 26 && store.runs[0].held().1 > (pages - 1) * 4_064);
        // Under the root each get looks up one page.
        *count = (store.runs[0].passed(), put + keys.len() as u64);
        if count.0 > count.1 {
            return Err(VICTIM);
        }
    }
    Ok(counts)
}

#[test]
fn the_cache_chooses_what_to_drop_in_steps_its_puts_and_finds_bound() {
    let counts = victim_law(Defect::None).unwrap();
    println!("the cache's steps to choose its drops, and the pages put and looked up, under bounds of 2 and 16 pages: {counts:?}");
    assert!(counts.iter().all(|count| count.0 > 0));
    assert_eq!(victim_law(Defect::VictimByScan), Err(VICTIM));
}

/// A reading: what the cache's choice of a victim costs a get that reads a page. A run of
/// a million rows has 1,568 leaf pages, more than the default bound holds. Gets that
/// walk the leaf pages in turn miss the cache each time under that bound, and under a
/// bound of 128 KiB, which holds the pages above the leaves and seven leaves; under a
/// bound that holds every page they read the block alone. The difference of the first two
/// is the choice of the page to drop and the two moves of the table at the default
/// bound, and the difference of the last two is the read of a page.
#[test]
#[ignore = "prints the cost of the cache's victim scan beside a page's read at a million rows"]
fn reading_of_the_cache_at_its_bound() {
    use std::time::Instant;
    let rows = 1_000_000u32;
    let (volume, run) = settled(rows, options());
    let mut readings = Vec::new();
    for cache in [Options::default().index_cache_bytes, 128 << 10, 64 << 20] {
        let options = Options {
            index_cache_bytes: cache,
            ..options()
        };
        let directory = WebDirectory::with_options(volume.clone(), options).unwrap();
        let store = directory.open(Path::new(""), 1).unwrap();
        let index_at = store.runs[0].data_bytes() + 16;
        // One key in each leaf page: 58 blocks of 11 rows.
        let walk = |store: &WebStore<Volume>| {
            for row in (0..rows).step_by(638) {
                assert!(store.get(&key_bytes(row)).unwrap().is_some());
            }
        };
        walk(&store);
        let (pages, blocks, _) = traced(&volume, run, index_at, || walk(&store));
        let mut times = Vec::new();
        for _ in 0..21 {
            let time = Instant::now();
            walk(&store);
            times.push(time.elapsed());
        }
        times.sort();
        let gets = rows.div_ceil(638);
        let held = store.runs[0].held().1;
        println!(
            "cache bound {cache} B: {held} B of pages held, about {} pages; {gets} gets read {pages} pages and {blocks} blocks; median {:?} a get, least {:?}",
            held / 4_064,
            times[10] / gets,
            times[0] / gets
        );
        readings.push((times[10] / gets, pages));
    }
    let nanos = |at: usize| readings[at].0.as_nanos() as f64;
    let (victim, read) = (nanos(0) - nanos(1), nanos(1) - nanos(2));
    println!(
        "the victim's choice at the default bound costs {victim:.0} ns a cold page, and a page's read {read:.0} ns: {:.2} of it",
        victim / read
    );
}
