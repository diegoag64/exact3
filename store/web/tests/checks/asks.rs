//! A writer's asks inside its slice's bound, and each asked once (LLP 1172.026.004 §5).
//!
//! The oldest run holds 1,200 rows under keys of 1,000 bytes, four to a block and three
//! blocks to a leaf page, so that 100 deletes of 40-byte keys, 4,600 bytes of a slice's
//! input, fall one in each leaf page. Each run above it holds one row. The deletes are
//! frozen and flushed into the newest run, so every older run is asked for each.
use super::run_law::Slices;
use super::{churn::Volume, *};
use exact_store_api::Operation;

const DIR: &str = "";
type Files = BTreeMap<FileNumber, Vec<u8>>;
const ROWS: u32 = 1_200;
const SPACE: u32 = 12;
const CALLS: &str = "a slice that asks older runs made more file calls than its law";

fn long(row: u32) -> Vec<u8> {
    let mut key = vec![0; 1_000];
    key[..4].copy_from_slice(&row.to_be_bytes());
    key
}

/// A key no run holds, behind the row's own.
fn short(row: u32) -> Vec<u8> {
    let mut key = vec![1; 40];
    key[..4].copy_from_slice(&row.to_be_bytes());
    key
}

fn settle(volume: &Volume, store: &mut WebStore<Volume>) {
    while {
        volume.serve(store);
        store.maintain().unwrap()
    } {}
    volume.serve(store);
}

/// The files of that list of `runs` at rest, built on those of a shorter list.
fn listed(runs: u32, shorter: Option<&Files>) -> Files {
    let files = shorter
        .cloned()
        .unwrap_or_else(|| Volume::new().bytes.take());
    let volume = Volume::from_files(files);
    let directory = WebDirectory::with_options(volume.clone(), never_frozen()).unwrap();
    let mut store = directory.open(Path::new(DIR), 1).unwrap();
    let flush = |store: &mut WebStore<Volume>, edits: Vec<Operation>| {
        for batch in edits.chunks(100) {
            let batch = Batch::new(batch.iter().cloned()).unwrap();
            store.commit(&batch, Durability::Relaxed).unwrap();
        }
        assert!(store.choose_job(Chosen::Flush(0)));
        settle(&volume, store);
    };
    let put = |row: u32| Operation::Put(long(row), vec![]);
    if shorter.is_none() {
        flush(&mut store, (0..ROWS).map(put).collect());
    }
    for level in store.runs.len() as u32..runs {
        flush(&mut store, vec![put(ROWS + level)]);
    }
    drop(store);
    volume.bytes.take()
}

/// What the flush of the spaced deletes cost.
#[derive(Debug)]
struct Asked {
    /// The deletes, and the index pages of the oldest run the job read for them.
    deletes: u64,
    pages: usize,
    /// The maintenance calls, the most file calls in one and the most bytes one read.
    slices: usize,
    calls: u64,
    read: u64,
    /// The law's calls for the slice's budget, and the pages one delete's asks may read.
    law: u64,
    term: u64,
}

/// The flush of the spaced deletes by a handle that has just opened `files`, and so
/// holds the roots of its runs alone, with `cache` bytes of index pages kept from then
/// on, in slices of `slice` bytes.
fn spaced(files: &Files, cache: usize, slice: usize, defect: Defect) -> Asked {
    let volume = Volume::from_files(files.clone());
    let options = Options {
        index_cache_bytes: cache,
        slice_bytes: slice,
        ..never_frozen()
    };
    let directory = WebDirectory::with_options(volume.clone(), options).unwrap();
    let mut store = directory.open(Path::new(DIR), 1).unwrap();
    let runs = store.runs.len() as u32;
    let deletes = (0..ROWS).step_by(SPACE as usize);
    let batch = Batch::new(deletes.map(|row| Operation::Delete(short(row)))).unwrap();
    store.commit(&batch, Durability::Relaxed).unwrap();
    store.defect = defect;
    let oldest = store.runs.last().unwrap();
    let (file, index) = (oldest.file.number, 16 + oldest.data_bytes());
    let behind = store.runs[1..].iter();
    let term = behind.map(|run| run.depth() as u64 - 1).sum();
    let mut slices = Slices::default();
    slices.asks = u64::MAX;
    assert!(store.choose_job(Chosen::Flush(1)));
    volume.read_trace.replace(Some(Vec::new()));
    slices.drain(&volume, &mut store).unwrap();
    let reads = volume.read_trace.take().unwrap();
    let pages = reads
        .iter()
        .filter(|read| read.0 == file && read.1 >= index);
    let pages = pages.map(|read| read.1).collect::<BTreeSet<_>>().len();
    // The job wrote none of the deletes and kept every row.
    assert_eq!(store.spared[0], u64::from(ROWS / SPACE));
    assert_eq!(store.spared[1], store.spared[0]);
    let mut rows = 0;
    store.range(ALL, &mut |_, _| (rows += 1, true).1).unwrap();
    assert_eq!(rows, ROWS + runs - 1);
    Asked {
        deletes: store.spared[0],
        pages,
        slices: slices.slices,
        calls: slices.peak_calls,
        read: slices.peak_read,
        law: 4 * (slice as u64 / (format::UNIT - 4)) + 11,
        term,
    }
}

fn law(asked: &Asked) -> Result<(), &'static str> {
    println!(
        "{} deletes reach {} pages of the oldest run: {} maintenance calls, at most {} file \
         calls and {} B read in one, against {} and {} for one delete's asks",
        asked.deletes, asked.pages, asked.slices, asked.calls, asked.read, asked.law, asked.term
    );
    if asked.calls > asked.law + asked.term {
        return Err(CALLS);
    }
    Ok(())
}

/// The slice law with the asks in it (W10), on a list of two runs and of four, by a
/// handle that holds the roots alone and by one that keeps no page. The seed charges a
/// slice nothing for the pages its asks read: one slice then reads a page for each delete.
#[test]
fn a_slice_that_asks_older_runs_stays_inside_its_file_calls() {
    let slice = Options::default().slice_bytes;
    let two = listed(2, None);
    let four = listed(4, Some(&two));
    let mut wrong = Vec::new();
    for (runs, files, cache) in [(2, &two, 4 << 20), (2, &two, 0), (4, &four, 4 << 20)] {
        for defect in [Defect::AsksUncharged, Defect::None] {
            print!("{runs} runs behind an open, {cache} B of pages kept, {defect:?}: ");
            let asked = spaced(files, cache, slice, defect);
            assert!(asked.pages as u64 >= asked.deletes, "{asked:?}");
            if law(&asked).is_err() != (defect != Defect::None) {
                wrong.push((runs, cache, defect, asked.calls));
            }
        }
    }
    assert_eq!(wrong, [], "the law refuses the seed and no other");
    // A slice of the least budget still takes a key, with nothing kept between slices.
    let least = spaced(&two, 0, manifest::MAX_BYTES, Defect::None);
    print!("slices of {} B: ", manifest::MAX_BYTES);
    assert_eq!(law(&least), Ok(()), "{least:?}");
}

/// What a flush of the deletes of 1,000 rows of 40-byte keys counts: the deletes it met,
/// those it did not write and the runs it asked. The oldest of `behind` runs holds the
/// rows, so each delete is written, 88 to a block, and the runs above it hold one row each.
fn filled(behind: u32, defect: Defect) -> [u64; 3] {
    let volume = Volume::new();
    let directory = WebDirectory::with_options(volume.clone(), never_frozen()).unwrap();
    let mut store = directory.open(Path::new(DIR), 1).unwrap();
    let flush = |store: &mut WebStore<Volume>, edits: Vec<Operation>| {
        let batch = Batch::new(edits).unwrap();
        store.commit(&batch, Durability::Relaxed).unwrap();
        assert!(store.choose_job(Chosen::Flush(0)));
        settle(&volume, store);
    };
    let puts = |rows: std::ops::Range<u32>| rows.map(|row| Operation::Put(short(row), vec![]));
    flush(&mut store, puts(0..1_000).collect());
    for level in 1..behind {
        flush(&mut store, puts(1_000 + level..1_001 + level).collect());
    }
    store.defect = defect;
    let deletes = (0..1_000).map(|row| Operation::Delete(short(row)));
    flush(&mut store, deletes.collect());
    let top = &store.runs[0];
    assert_eq!((top.deletes, top.rows), (1_000, 1_000));
    assert!(top.blocks(&mut *store.files.borrow_mut()).len() == 12);
    store.spared
}

/// A delete is asked once (W10): at most one test of a filter for each delete a job
/// meets and each run behind its output, where the deletes fill eleven blocks and each
/// is decided before the block it does not fit is written. The seed decides again behind
/// each such block.
#[test]
fn a_delete_whose_block_is_full_is_asked_once() {
    for behind in [1, 3] {
        let [met, unwritten, asked] = filled(behind, Defect::None);
        let seeded = filled(behind, Defect::AsksAtEachFit);
        println!(
            "{behind} runs behind: a flush met {met} deletes, wrote {} and asked {asked} runs; \
             the seed met {} and asked {}",
            met - unwritten,
            seeded[0],
            seeded[2]
        );
        assert_eq!((met, unwritten), (1_000, 0));
        assert!(asked <= met * u64::from(behind), "{asked} asks");
        assert_eq!(seeded[2], asked + 11 * u64::from(behind));
    }
}
