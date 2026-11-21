//! LLP 1172.026.004.000 §6, "What a slot's counts may be": a count of seven runs is
//! reserved, and this build reads and writes five and six. A slot that states seven
//! under a right checksum refuses an open, a read of
//! the manifests and a destroy as format 1 that this build does not read, whatever the
//! other slot holds, and no file changes. Under a wrong checksum, or with counts that do
//! not fit the slot, it is torn as any slot is.
use super::churn::Volume;
use super::jobs::layered;
use super::*;
use format::{checksum, header};

const DIR: &str = "";
pub(super) const ROLLED_BACK: &str =
    "the open fell back to the other slot and reported a run the refused slot names as debris";
pub(super) const NO_MANIFEST: &str = "the open read the refused slot as torn and found no manifest";
pub(super) const OPENED: &str =
    "the open answered something other than the format it does not read";
const READ: &str = "a read of the manifests was not refused as a format this build does not read";
pub(super) const DESTROYED: &str = "a destroy went ahead over a slot this build does not read";
pub(super) const DESTROY: &str =
    "a destroy answered something other than the format it does not read";
const CHANGED: &str = "a refused call changed a file";

/// What holds the other slot beside the one that states the counts.
#[derive(Clone, Copy, Debug)]
pub(super) enum Beside {
    Nothing,
    /// The manifest of four runs this build's writer published, under a lower generation.
    Older,
    /// The same manifest under a higher generation.
    Newer,
}

pub(super) struct Stated {
    pub(super) volume: Volume,
    pub(super) before: BTreeMap<FileNumber, Vec<u8>>,
    /// The four runs this build listed, newest first.
    pub(super) listed: Vec<FileNumber>,
    /// The runs only the stated slot names.
    pub(super) above: Vec<FileNumber>,
}

impl Stated {
    pub(super) fn unchanged(&self) -> Result<(), &'static str> {
        let same = *self.volume.bytes.borrow() == self.before;
        same.then_some(()).ok_or(CHANGED)
    }
}

/// A store of four runs this build wrote, and in its other slot one that states `count`
/// runs and `logs` logs under a checksum where those counts put it, changed by `edit`.
/// The runs above the fourth are files the directory holds, as a later build's would be.
/// A slot of four names one such run as its newest, in place of the oldest listed.
pub(super) fn stated(
    count: usize,
    logs: u32,
    beside: Beside,
    edit: impl FnOnce(&mut Vec<u8>),
) -> Stated {
    let (volume, store) = layered(4, 20, Options::default(), Defect::None);
    let listed = store.listed();
    drop(store);
    let (selected, state) = manifest::latest(&mut volume.clone(), Defect::None)
        .unwrap()
        .unwrap();
    let mut files = volume.bytes.borrow_mut();
    // A writer of this build states at most four.
    assert_eq!(files[&selected][36..40], 4u32.to_le_bytes());
    let mut runs: Vec<crate::run::File> = state.runs().collect();
    // Above every file the store holds, the two it asked for ahead among them.
    let free = files.keys().max().unwrap() + 1;
    let above: Vec<FileNumber> = (free..).take((count - 4).max(1)).collect();
    for &number in &above {
        let newest = files[&runs[0].number].clone();
        files.insert(number, newest);
        runs.insert(0, crate::run::File { number, ..runs[0] });
    }
    runs.truncate(count);
    let generation = match beside {
        Beside::Newer => state.generation - 1,
        _ => state.generation + 1,
    };
    let mut bytes = header(1);
    bytes.extend(generation.to_le_bytes());
    bytes.extend(state.epoch.to_le_bytes());
    bytes.extend((free + 4).to_le_bytes());
    bytes.extend((count as u32).to_le_bytes());
    for run in runs {
        bytes.extend(run.number.to_le_bytes());
        bytes.extend(run.length.to_le_bytes());
        bytes.extend(run.checksum.to_le_bytes());
    }
    bytes.extend(logs.to_le_bytes());
    for log in (state.log.unwrap()..).take(logs as usize) {
        bytes.extend(log.to_le_bytes());
    }
    bytes.extend(state.first.to_le_bytes());
    bytes.extend(checksum(&[&bytes]).to_le_bytes());
    assert!(
        bytes.len() <= manifest::MAX_BYTES,
        "{count} runs and {logs} logs do not fit"
    );
    bytes.resize(manifest::MAX_BYTES, 0);
    edit(&mut bytes);
    files.insert(1 - selected, bytes);
    if matches!(beside, Beside::Nothing) {
        files.insert(selected, Vec::new());
    }
    let before = files.clone();
    drop(files);
    Stated {
        volume,
        before,
        listed,
        above,
    }
}

pub(super) fn directory(stated: &Stated, defect: Defect) -> WebDirectory<Volume> {
    let mut directory = WebDirectory::new(stated.volume.clone());
    directory.defect = defect;
    directory
}

pub(super) fn unsupported() -> Refusal {
    Refusal::UnsupportedFormat { version: 1 }
}

/// An open and a read of the manifests are refused, and every file is as it was.
fn open_is_refused(
    count: usize,
    logs: u32,
    beside: Beside,
    defect: Defect,
) -> Result<(), &'static str> {
    refuses_open(stated(count, logs, beside, |_| {}), defect)
}

pub(super) fn refuses_open(stated: Stated, defect: Defect) -> Result<(), &'static str> {
    let directory = directory(&stated, defect);
    match directory.open(Path::new(DIR), 1) {
        Err(refusal) if refusal == unsupported() => {}
        Err(Refusal::CannotRecover(_)) => return Err(NO_MANIFEST),
        Ok(store)
            if stated
                .above
                .iter()
                .all(|run| store.finished().contains(run)) =>
        {
            assert_eq!(store.listed(), stated.listed);
            return Err(ROLLED_BACK);
        }
        _ => return Err(OPENED),
    }
    stated.unchanged()?;
    if directory.read_manifests(Path::new(DIR)).err() != Some(unsupported()) {
        return Err(READ);
    }
    stated.unchanged()
}

/// A destroy is refused, publishes nothing and asks for no file's removal.
fn destroy_is_refused(
    count: usize,
    logs: u32,
    beside: Beside,
    defect: Defect,
) -> Result<(), &'static str> {
    refuses_destroy(stated(count, logs, beside, |_| {}), defect)
}

pub(super) fn refuses_destroy(stated: Stated, defect: Defect) -> Result<(), &'static str> {
    match directory(&stated, defect).destroy_checked(Path::new(DIR)) {
        Err(refusal) if refusal == unsupported() => {}
        Ok(_) => return Err(DESTROYED),
        Err(_) => return Err(DESTROY),
    }
    stated.unchanged()
}

pub(super) const PLACES: [Beside; 3] = [Beside::Nothing, Beside::Older, Beside::Newer];

#[test]
fn a_reserved_count_of_runs_refuses_the_open_and_the_destroy_whatever_the_other_slot_holds() {
    // The count alone, then with the most logs that fit beside it, which fill the slot,
    // and the counts of logs this build does not read beside five and six runs.
    for (count, logs) in [(7, 1), (7, 4), (5, 12), (6, 8)] {
        for beside in PLACES {
            let named = format!("{count} runs and {logs} logs beside {beside:?}");
            assert_eq!(
                open_is_refused(count, logs, beside, Defect::None),
                Ok(()),
                "{named}"
            );
            assert_eq!(
                destroy_is_refused(count, logs, beside, Defect::None),
                Ok(()),
                "{named}"
            );
        }
    }
    println!("reserved counts of runs: 12 slots refuse an open, a read of the manifests and a destroy, with every file unchanged");
}

#[test]
fn seeded_store_that_reads_a_reserved_count_of_runs_as_torn_is_refused() {
    let seed = Defect::ReservedRunsTorn;
    for count in [7] {
        assert_eq!(
            open_is_refused(count, 1, Beside::Nothing, seed),
            Err(NO_MANIFEST)
        );
        assert_eq!(
            open_is_refused(count, 1, Beside::Older, seed),
            Err(ROLLED_BACK)
        );
        assert_eq!(
            open_is_refused(count, 1, Beside::Newer, seed),
            Err(ROLLED_BACK)
        );
        assert_eq!(
            destroy_is_refused(count, 1, Beside::Nothing, seed),
            Err(DESTROY)
        );
        assert_eq!(
            destroy_is_refused(count, 1, Beside::Older, seed),
            Err(DESTROYED)
        );
        assert_eq!(
            destroy_is_refused(count, 1, Beside::Newer, seed),
            Err(DESTROYED)
        );
    }
}

/// What an open answers over a slot that is torn: the runs it lists and the files it
/// reports as debris, or its refusal.
pub(super) fn torn(
    count: usize,
    logs: u32,
    beside: Beside,
    edit: impl FnOnce(&mut Vec<u8>),
) -> Result<(Vec<FileNumber>, Vec<FileNumber>, Stated), Refusal> {
    let stated = stated(count, logs, beside, edit);
    let store = directory(&stated, Defect::None).open(Path::new(DIR), 1)?;
    Ok((store.listed(), store.finished().to_vec(), stated))
}

#[test]
fn a_reserved_count_under_a_wrong_checksum_or_counts_that_do_not_fit_are_torn() {
    let no_manifest = Refusal::CannotRecover("neither manifest identifies the files".into());
    let edits: [(&str, usize, u32, fn(&mut Vec<u8>)); 5] = [
        ("a bit of the generation", 7, 1, |bytes| bytes[20] ^= 1),
        ("a bit of the checksum", 7, 1, |bytes| bytes[172] ^= 1),
        ("a byte after the checksum", 7, 1, |bytes| bytes[183] = 1),
        ("a byte past the slot", 7, 1, |bytes| bytes.push(0)),
        // Eight runs fill the slot with no log: the checksum holds, and the count does
        // not fit.
        ("eight runs", 8, 0, |_| {}),
    ];
    for (name, count, logs, edit) in edits {
        let (listed, debris, stated) = torn(count, logs, Beside::Older, edit).expect(name);
        assert_eq!(listed, stated.listed, "{name}");
        assert!(
            stated.above.iter().all(|run| debris.contains(run)),
            "{name}"
        );
        let alone = torn(count, logs, Beside::Nothing, edit).map(|_| ());
        assert_eq!(alone, Err(no_manifest.clone()), "{name}");
    }
}

/// A handle open when a later build publishes a list of seven acknowledges nothing more:
/// its writer check, in a commit or made by its host, is refused and stops it.
#[test]
fn a_writer_that_finds_a_reserved_count_of_runs_acknowledges_nothing_more() {
    for by_host in [false, true] {
        let (volume, mut store) = layered(4, 20, Options::default(), Defect::None);
        let later = stated(7, 1, Beside::Older, |_| {});
        *volume.bytes.borrow_mut() = later.before.clone();
        let refused = match by_host {
            true => store.claim(),
            false => store.commit(&Batch::default(), Durability::Strict),
        };
        assert_eq!(refused, Err(unsupported()), "by the host: {by_host}");
        assert_eq!(store.maintain(), Err(unsupported()));
        assert_eq!(*volume.bytes.borrow(), later.before);
    }
}
