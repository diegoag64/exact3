//! A job's reads of its inputs' blocks (LLP 1172.026.004 §5), at every block length and
//! every slice the options admit. A cursor reads on a slice at the block it lacks, or
//! that block alone, into the block's own buffer, where the block is as long as a slice.
//! Counted from the trace of file reads, for each input: the reads of its blocks, the
//! bytes of blocks it holds, and the most bytes its cursor kept of what it read ahead.
use super::{churn::Volume, run_law::key_bytes, *};
use exact_store_api::Operation;

const DIR: &str = "";
const READS: &str = "a job read an input's blocks in more reads than two for each slice of them";
const SHORT: &str = "a job read blocks of at most 4,096 bytes in more reads than a slice a read";
const KEPT: &str = "a job's cursor kept more than a slice of what it read ahead";

/// A store of one run for each of `inputs`, which puts a value of each length it states
/// under rising keys that fall between the keys of the other runs.
pub(super) fn runs(inputs: &[Vec<usize>]) -> (Volume, WebStore<Volume>) {
    let volume = Volume::new();
    let options = super::tree_law::options();
    let directory = WebDirectory::with_options(volume.clone(), options).unwrap();
    let mut store = directory.open(Path::new(DIR), 1).unwrap();
    let count = inputs.len() as u32;
    for (run, values) in inputs.iter().enumerate() {
        let (mut edits, mut bytes) = (Vec::new(), 0);
        for (row, &length) in values.iter().enumerate() {
            let key = key_bytes(row as u32 * count + run as u32).to_vec();
            edits.push(Operation::Put(key, vec![run as u8 + 1; length]));
            bytes += length;
            if bytes >= 1 << 20 || row + 1 == values.len() {
                let batch = Batch::new(edits.drain(..)).unwrap();
                store.commit(&batch, Durability::Relaxed).unwrap();
                bytes = 0;
            }
        }
        store.commit(&Batch::default(), Durability::Strict).unwrap();
        assert!(store.choose_job(Chosen::Flush(0)));
        while {
            volume.serve(&store);
            store.maintain().unwrap()
        } {}
        volume.serve(&store);
    }
    assert_eq!(store.runs.len(), inputs.len());
    (volume, store)
}

/// What the join of every run read: for each input, oldest first, its reads of blocks,
/// the bytes of its blocks and its longest block; and the most a cursor kept.
#[derive(Debug)]
struct Found {
    reads: Vec<u64>,
    data: Vec<u64>,
    longest: Vec<u64>,
    kept: usize,
}

/// The join of the runs of `inputs` in slices of `slice` bytes, B. The law (W10), for
/// each input of D bytes of blocks, at any block length: at most 2 D / B + 2 reads,
/// since two reads that follow one another use B bytes between them; where no block is
/// above 4,096 bytes and B is, at most D / (B - 4,096) + 1; and a cursor keeps at most B
/// bytes, or 1 MiB where B is more, beside its block.
fn joined(inputs: &[Vec<usize>], slice: usize, defect: Defect) -> Result<Found, &'static str> {
    let (volume, mut store) = runs(inputs);
    store.defect = defect;
    store.options.slice_bytes = slice;
    let most = slice.min(1 << 20);
    let shapes: Vec<(FileNumber, u64, u64)> = (store.runs.iter().rev())
        .map(|run| {
            let blocks = run.blocks(&mut *store.files.borrow_mut());
            let longest = blocks.iter().map(|block| block.1).max().unwrap();
            (run.file.number, run.data_bytes(), longest.into())
        })
        .collect();
    assert!(store.choose_job(Chosen::Join(inputs.len())));
    volume.read_trace.replace(Some(Vec::new()));
    let mut kept = 0;
    while {
        volume.serve(&store);
        let more = store.maintain().unwrap();
        let cursors = store.merge.iter().flat_map(|merge| &merge.cursors);
        kept = kept.max(cursors.map(|cursor| cursor.kept()).max().unwrap_or(0));
        more
    } {}
    let trace = volume.read_trace.take().unwrap();
    let reads = |&(file, data, _): &(FileNumber, u64, u64)| {
        let block =
            |read: &&(FileNumber, u64, usize)| read.0 == file && read.1 >= 16 && read.1 < 16 + data;
        trace.iter().filter(block).count() as u64
    };
    let found = Found {
        reads: shapes.iter().map(reads).collect(),
        data: shapes.iter().map(|shape| shape.1).collect(),
        longest: shapes.iter().map(|shape| shape.2).collect(),
        kept,
    };
    println!("a join in slices of {slice} B: {found:?}");
    assert_eq!(store.runs.len(), 1);
    for input in 0..inputs.len() {
        let (reads, data) = (found.reads[input], found.data[input]);
        if reads > 2 * data / most as u64 + 2 {
            return Err(READS);
        }
        let short = found.longest[input] <= 4_096 && most > 4_096;
        if short && reads > data / (most as u64 - 4_096) + 1 {
            return Err(SHORT);
        }
    }
    if kept > most {
        return Err(KEPT);
    }
    Ok(found)
}

/// Twenty pairs of a full block of eleven rows and a block of one value that is as long
/// as the slice, beside a run of one row.
fn alternating(slice: usize) -> [Vec<usize>; 2] {
    let pair = (0..12).map(|row| if row == 11 { slice - 50 } else { 326 });
    [pair.cycle().take(240).collect(), vec![300]]
}

/// A run whose blocks alternate a full block and one as long as the slice is read in
/// two reads a pair, forty, where a slice a read less a block would be twenty-six: the
/// read that begins at the full block ends inside the long one, which is then read
/// alone. Two reads for each slice hold it, and hold at the least slice the options
/// admit, where each block of rows is read alone.
#[test]
fn a_job_reads_blocks_of_any_length_in_two_reads_a_slice() {
    let slice = 32 << 10;
    let found = joined(&alternating(slice), slice, Defect::None).unwrap();
    assert_eq!(found.longest[0], slice as u64);
    assert_eq!(found.reads, [40, 1]);
    assert!(found.reads[0] > found.data[0] / (slice as u64 - 4_096) + 1);
    let rows = [vec![300; 250], vec![300; 250], vec![300; 250]];
    let least = joined(&rows, manifest::MAX_BYTES, Defect::None).unwrap();
    assert!(least.reads.iter().all(|&reads| reads == 23) && least.kept <= manifest::MAX_BYTES);
}

/// Rows in slices of 8 KiB at 250 and at 2,200 rows a run: the reads grow with the
/// blocks, a slice less a block a read.
#[test]
#[ignore = "hourly: a job's reads of rows at 250 and at 2,200 rows a run"]
fn hourly_a_job_reads_rows_a_slice_less_a_block_a_read() {
    let rows = [vec![300; 250], vec![300; 250], vec![300; 250]];
    let (small, large) = (
        joined(&rows, 8 << 10, Defect::None).unwrap(),
        joined(&[vec![300; 2_200], vec![300; 2_200]], 8 << 10, Defect::None).unwrap(),
    );
    assert!(large.data[0] >= 8 * small.data[0] && large.reads[0] >= 4 * small.reads[0]);
}

/// Six inputs that each begin with a block of `long` bytes, four slices or more, and go
/// on in rows.
fn long_blocks(long: usize, defect: Defect) -> Result<Found, &'static str> {
    let input: Vec<usize> = [long].into_iter().chain([300; 40]).collect();
    joined(&vec![input; 6], 32 << 10, defect)
}

/// A block longer than a slice is read into its own buffer, and no cursor keeps more
/// than a slice: counted over six inputs that each hold a block of 128 KiB and, hourly,
/// of 1 MiB.
#[test]
fn a_block_longer_than_a_slice_is_read_alone_and_not_kept() {
    let found = long_blocks(128 << 10, Defect::None).unwrap();
    assert!(found.longest.iter().all(|&longest| longest > 128 << 10));
}

#[test]
#[ignore = "hourly: six inputs that each hold a block of 1 MiB"]
fn hourly_a_block_of_a_mebibyte_is_read_alone_and_not_kept() {
    let found = long_blocks(1 << 20, Defect::None).unwrap();
    assert!(found.longest.iter().all(|&longest| longest > 1 << 20));
}

/// A cursor that reads a long block through what it keeps holds that block twice, and a
/// job that reads each block in a call of its own reads rows a block a read.
#[test]
fn seeded_cursors_that_keep_a_long_block_or_read_by_block_are_refused() {
    assert_eq!(
        long_blocks(128 << 10, Defect::LongBlockKept).map(drop),
        Err(KEPT)
    );
    let rows = [vec![300; 250], vec![300; 250]];
    assert_eq!(
        joined(&rows, 32 << 10, Defect::ReadsByBlock).map(drop),
        Err(READS)
    );
}

const TRUSTED: &str = "a job published a run from a block whose checksum fails";

/// One bit of a value is flipped in the `block`th block of the middle input of a join
/// of three, which the job takes from the middle of a read: no read begins at it. The
/// job checks every block of what it reads ahead, so the call that reaches the block is
/// refused, nothing is published, and the handle answers that refusal from then on.
/// Point reads take each block in a read of its own, so only a job meets this.
fn flipped(block: usize, defect: Defect) -> Result<Refusal, &'static str> {
    let (volume, mut store) = runs(&[vec![300; 250], vec![300; 250], vec![300; 250]]);
    store.defect = defect;
    let middle = store.runs[1].file.number;
    let at = 16 + 3_810 * block;
    volume.bytes.borrow_mut().get_mut(&middle).unwrap()[at + 100] ^= 1;
    let before = (store.listed(), store.state.generation);
    assert!(store.choose_job(Chosen::Join(3)));
    volume.read_trace.replace(Some(Vec::new()));
    let mut refusal = None;
    for _ in 0..4_096 {
        volume.serve(&store);
        match store.maintain() {
            Ok(true) => {}
            Ok(false) => break,
            Err(refused) => {
                refusal = Some(refused);
                break;
            }
        }
    }
    let trace = volume.read_trace.take().unwrap();
    let read = |read: &(FileNumber, u64, usize)| read.0 == middle && read.1 < at as u64;
    let begun = |read: &(FileNumber, u64, usize)| read.0 == middle && read.1 == at as u64;
    assert!(trace.iter().any(read) && !trace.iter().any(begun));
    let Some(refusal) = refusal else {
        return Err(TRUSTED);
    };
    assert_eq!(store.maintain(), Err(refusal.clone()));
    assert_eq!((store.listed(), store.state.generation), before);
    Ok(refusal)
}

#[test]
fn a_job_checks_every_block_of_what_it_reads_ahead() {
    for block in [1, 2, 9] {
        let refusal = flipped(block, Defect::None).unwrap();
        assert_eq!(
            refusal,
            Refusal::CannotRecover("run block checksum failed".into()),
            "block {block}"
        );
    }
}

/// A job that checks only the block a read begins at publishes the flipped bit.
#[test]
fn seeded_job_that_trusts_the_blocks_behind_the_first_of_a_read_is_refused() {
    for block in [1, 2] {
        assert_eq!(flipped(block, Defect::ReadAheadTrusted), Err(TRUSTED));
    }
}
