//! What a job does for each entry of its slices (LLP 1172.026.004 §5; W10). A slice is cut
//! by bytes, so a slice of short entries holds many, and a call costs by them. Counted:
//! the pairs of keys put in order, and the bytes taken through the checksum's tables.
use super::{ahead::runs, churn::Volume, *};
use exact_store_api::Operation;

const ORDERED: &str = "a job put more pairs of keys in order than an input for each entry";
const SUMMED: &str = "a job summed more than its files and each key it read once";

/// The join of `inputs` runs of `rows` entries each, whose keys fall between one
/// another's, under values of `value` bytes. The law, for E entries read from I inputs
/// of B blocks, into an output of O blocks: at most I E + (I + 2) (B + O) + I pairs of
/// keys are put in order, one an entry as its block is read, one less than the inputs
/// that hold a key as the least is chosen, and two a block and a choice more where a
/// block is full; and the bytes summed sixteen a step are at most the files read and
/// written and the keys once, since a key's checksum sets its filter bits in the block
/// it is read from and in the block it is written to.
fn joined(
    inputs: usize,
    rows: usize,
    value: usize,
    defect: Defect,
) -> Result<[u64; 2], &'static str> {
    merged(inputs, rows, value, false, defect)
}

/// The same with the frozen memtable where `frozen`: a flush that takes every run with
/// it, of `rows` keys more, each beside a key of the runs. The memtable is an input, so
/// I is one more; its entries are read from no block and its keys are summed once.
fn merged(
    inputs: usize,
    rows: usize,
    value: usize,
    frozen: bool,
    defect: Defect,
) -> Result<[u64; 2], &'static str> {
    let (volume, mut store) = runs(&vec![vec![value; rows]; inputs]);
    if frozen {
        let beside = |row| {
            let mut key = super::run_law::key_bytes(row as u32);
            key[5] = 1;
            Operation::Put(key.to_vec(), vec![9; value])
        };
        let batch = Batch::new((0..rows).map(beside)).unwrap();
        store.commit(&batch, Durability::Relaxed).unwrap();
    }
    store.defect = defect;
    let blocks = |store: &WebStore<Volume>| -> u64 {
        let files = &mut *store.files.borrow_mut();
        store
            .runs
            .iter()
            .map(|run| run.blocks(files).len() as u64)
            .sum()
    };
    let lengths =
        |store: &WebStore<Volume>| store.runs.iter().map(|run| run.file.length).sum::<u64>();
    let (read, files) = (blocks(&store), lengths(&store));
    let all = inputs + usize::from(frozen);
    let keys = (all * rows * super::run_law::key_bytes(0).len()) as u64;
    let chosen = [Chosen::Join(inputs), Chosen::Flush(inputs)][usize::from(frozen)];
    assert!(store.choose_job(chosen));
    (super::parts::compares(), super::parts::taken());
    while {
        volume.serve(&store);
        store.maintain().unwrap()
    } {}
    let (ordered, [_, summed]) = (super::parts::compares(), super::parts::taken());
    assert_eq!(
        (store.runs.len(), store.runs[0].rows),
        (1, (all * rows) as u64)
    );
    let (entries, inputs) = ((all * rows) as u64, all as u64);
    let pairs = inputs * entries + (inputs + 2) * (read + blocks(&store)) + inputs;
    let bytes = files + lengths(&store) + keys;
    println!(
        "a join of {inputs} runs of {rows} entries under {value} B: {ordered} pairs of keys of {pairs}, \
         {summed} B summed of {bytes}, {keys} B of keys"
    );
    if ordered > pairs {
        return Err(ORDERED);
    }
    if summed > bytes {
        return Err(SUMMED);
    }
    Ok([ordered, summed])
}

/// At 250 and at 2,000 entries an input, of three inputs, under no value and under 300
/// bytes: the pairs and the bytes grow with the entries and stay inside the law.
#[test]
fn a_job_orders_an_input_for_each_entry_and_sums_each_key_once() {
    for value in [0, 300] {
        let small = joined(3, 250, value, Defect::None).unwrap();
        let large = joined(3, 2_000, value, Defect::None).unwrap();
        assert!(
            large[0] >= 7 * small[0] && large[0] <= 9 * small[0],
            "{small:?} {large:?}"
        );
    }
    assert!(joined(2, 2_000, 0, Defect::None).is_ok());
    for rows in [250, 2_000] {
        assert!(merged(2, rows, 0, true, Defect::None).is_ok());
    }
}

/// A run of two blocks of two one-byte keys each, read by a cursor; `patch` is put over
/// the first key of the first block, under a block checksum that holds.
fn read(keys: [[u8; 2]; 2], patch: Option<u8>, defect: Defect) -> Result<(), Refusal> {
    let mut tree = crate::run::Tree::default();
    let (mut bytes, mut first) = (crate::format::header(3), 0);
    for keys in keys {
        let mut block = crate::run::BlockBuilder::default();
        (keys.iter()).for_each(|key| block.push(&[*key], Some(&[1]), None, None));
        bytes.extend(block.finish(bytes.len() as u64, &mut tree, None)?);
        first = [first, bytes.len()][usize::from(first == 0)];
    }
    if let Some(key) = patch {
        // The first block begins at 16: an entry's header of six bytes, then its key.
        bytes[22] = key;
        let sum = crate::format::checksum(&[&bytes[16..first - 4]]);
        bytes[first - 4..first].copy_from_slice(&sum.to_le_bytes());
    }
    while let Some(page) = tree.page(bytes.len() as u64) {
        bytes.extend(page);
    }
    let (footer, checksum) = tree.footer(bytes.len() as u64, (4, 0), 1, 1).unwrap();
    bytes.extend(footer);
    let (number, length) = (9, bytes.len() as u64);
    let mut files = Volume::new();
    files.bytes.borrow_mut().insert(number, bytes);
    let file = crate::run::File {
        number,
        length,
        checksum,
    };
    let run = crate::run::Run::open(&mut files, file, (Err(2), false), 0, defect)?;
    let mut cursor = crate::run::Cursor::new(false, false, [None, None], 0);
    let all = (
        exact_store_api::Bound::Unbounded,
        exact_store_api::Bound::Unbounded,
    );
    cursor.load(&run, &mut files, all, defect)
}

fn bounds() -> Result<(), Refusal> {
    Err(Refusal::CannotRecover(
        "run block entries are out of bounds".into(),
    ))
}

/// The comparison that holds a block below the block after it is made once, behind the
/// block's last key, and refuses the block as the comparison an entry did: the first
/// block holds `c`, and the second begins at `b`.
#[test]
fn a_block_that_reaches_the_block_after_it_is_refused() {
    assert_eq!(read([*b"ac", *b"bd"], None, Defect::None), bounds());
}

#[test]
fn seeded_read_that_holds_no_block_below_the_next_is_refused() {
    assert_eq!(
        read([*b"ac", *b"bd"], None, Defect::BlockPastTheNext),
        Ok(())
    );
}

/// The one comparison of a block's first entry is with the key that names the block,
/// and holds it equal: a first key below that key and one above it are both refused
/// there, before the block's filter is looked at.
#[test]
fn a_block_whose_first_key_is_not_the_key_that_names_it_is_refused() {
    assert_eq!(read([*b"bd", *b"fh"], None, Defect::None), Ok(()));
    for key in [b'a', b'c'] {
        assert_eq!(read([*b"bd", *b"fh"], Some(key), Defect::None), bounds());
    }
}

#[test]
fn seeded_read_that_takes_a_first_key_below_its_name_is_refused() {
    let read = read([*b"bd", *b"fh"], Some(b'a'), Defect::FirstKeyBelowItsName);
    assert!(read.is_err() && read != bounds(), "{read:?}");
}

#[test]
fn seeded_job_that_orders_its_inputs_in_three_passes_is_refused() {
    assert_eq!(joined(3, 250, 0, Defect::ComparesEachPass), Err(ORDERED));
    assert_eq!(
        joined(3, 2_000, 300, Defect::ComparesEachPass),
        Err(ORDERED)
    );
}

#[test]
fn seeded_job_that_sums_a_key_again_as_it_writes_it_is_refused() {
    assert_eq!(joined(3, 250, 0, Defect::HashesAtEachWrite), Err(SUMMED));
    assert_eq!(joined(3, 2_000, 0, Defect::HashesAtEachWrite), Err(SUMMED));
}
