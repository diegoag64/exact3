//! LLP 1172.026.004.000 §4, rule 4: under the magic and a header checksum that holds,
//! format 1 with a kind or a byte 11 this build does not write is a format this build does
//! not read. A crash cannot write that header, since a changed byte fails the checksum;
//! a later build can. In a slot it refuses an open, a read of the manifests, a destroy and
//! a writer's check, whatever the other slot holds, and no file changes. In a file the
//! manifest names it refuses the open and the destroy, which reads 16 bytes of each
//! (§6). A numbered file no manifest names is debris.
use super::churn::Volume;
use super::jobs::layered;
use super::reserved::{
    refuses_destroy, refuses_open, stated, torn, unsupported, Beside, Stated, DESTROY, DESTROYED,
    NO_MANIFEST, PLACES, ROLLED_BACK,
};
use super::*;
use exact_store_api::Operation;
use format::checksum;

const DIR: &str = "";

/// The headers a later build of format 1 might write, as a kind and a byte 11: a kind
/// this build has none of, and each kind it writes over a byte 11 it does not.
const LATER: [(u8, u8); 8] = [
    (0, 0),
    (4, 0),
    (255, 0),
    (4, 12),
    (1, 1),
    (1, 12),
    (3, 1),
    (2, 13),
];

/// Writes `kind` and `unit` into a file's header, under a header checksum that holds
/// (`sealed`) or the one it had.
fn head(bytes: &mut [u8], (kind, unit): (u8, u8), sealed: bool) {
    (bytes[10], bytes[11]) = (kind, unit);
    if sealed {
        let sum = checksum(&[&bytes[..12]]);
        bytes[12..16].copy_from_slice(&sum.to_le_bytes());
    }
}

/// A slot of four runs and one log that a later build published over this build's store,
/// with `later` as its header and its own checksum over every byte before it.
fn slot(later: (u8, u8), sealed: bool, beside: Beside) -> Stated {
    stated(4, 1, beside, |bytes| {
        head(bytes, later, sealed);
        let sum = checksum(&[&bytes[..120]]);
        bytes[120..124].copy_from_slice(&sum.to_le_bytes());
    })
}

#[test]
fn a_header_this_build_does_not_write_refuses_the_open_and_the_destroy_in_either_slot() {
    for later in LATER {
        for beside in PLACES {
            let named = format!(
                "kind {} and byte 11 of {} beside {beside:?}",
                later.0, later.1
            );
            let open = refuses_open(slot(later, true, beside), Defect::None);
            assert_eq!(open, Ok(()), "{named}");
            let destroy = refuses_destroy(slot(later, true, beside), Defect::None);
            assert_eq!(destroy, Ok(()), "{named}");
        }
    }
    println!("headers of a later build: 24 slots refuse an open, a read of the manifests and a destroy, with every file unchanged");
}

#[test]
fn seeded_store_that_reads_a_later_header_as_torn_is_refused() {
    let seed = Defect::LaterHeaderTorn;
    for later in LATER {
        let open = |beside| refuses_open(slot(later, true, beside), seed);
        let destroy = |beside| refuses_destroy(slot(later, true, beside), seed);
        assert_eq!(open(Beside::Nothing), Err(NO_MANIFEST));
        assert_eq!(open(Beside::Older), Err(ROLLED_BACK));
        assert_eq!(open(Beside::Newer), Err(ROLLED_BACK));
        assert_eq!(destroy(Beside::Nothing), Err(DESTROY));
        assert_eq!(destroy(Beside::Older), Err(DESTROYED));
        assert_eq!(destroy(Beside::Newer), Err(DESTROYED));
    }
}

/// A wrong header checksum is a damaged header whatever it states, and a manifest's slot
/// under a log's or a run's header, as this build writes them, is torn as it was.
#[test]
fn a_header_under_a_wrong_checksum_or_of_another_kind_this_build_writes_is_torn() {
    let no_manifest = Refusal::CannotRecover("neither manifest identifies the files".into());
    let slots = LATER
        .map(|later| (later, false))
        .into_iter()
        .chain([((2, 12), true), ((3, 0), true)]);
    for (later, sealed) in slots {
        let named = format!("kind {} and byte 11 of {}", later.0, later.1);
        let edit = |bytes: &mut Vec<u8>| head(bytes, later, sealed);
        let (listed, debris, stated) = torn(4, 1, Beside::Older, edit).expect(&named);
        assert_eq!(listed, stated.listed, "{named}");
        assert!(
            stated.above.iter().all(|run| debris.contains(run)),
            "{named}"
        );
        let alone = torn(4, 1, Beside::Nothing, edit).map(|_| ());
        assert_eq!(alone, Err(no_manifest.clone()), "{named}");
    }
}

/// A handle open when a later build publishes such a slot acknowledges nothing more.
#[test]
fn a_writer_that_finds_a_later_header_acknowledges_nothing_more() {
    for by_host in [false, true] {
        let (volume, mut store) = layered(4, 20, Options::default(), Defect::None);
        let later = slot((4, 0), true, Beside::Older);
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

/// What an open answers over a store of four runs whose file `file` has `later` as its
/// header: its refusal, or the files it reports as debris. No file changes either way.
fn named(file: impl Fn(&WebStore<Volume>) -> FileNumber, later: (u8, u8)) -> Result<(), Refusal> {
    let (volume, store) = layered(4, 20, Options::default(), Defect::None);
    let file = file(&store);
    drop(store);
    head(
        volume.bytes.borrow_mut().get_mut(&file).unwrap(),
        later,
        true,
    );
    let before = volume.bytes.borrow().clone();
    let opened = WebDirectory::new(volume.clone()).open(Path::new(DIR), 1);
    assert!(
        *volume.bytes.borrow() == before,
        "a refused open changed a file"
    );
    opened.map(drop)
}

/// A run or a log the manifest names is live, so a header this build does not write on
/// one refuses the open as the slot's does. A kind this build writes in the wrong place
/// is damage, as it was.
#[test]
fn a_named_file_under_a_header_this_build_does_not_write_refuses_the_open() {
    let newest = |store: &WebStore<Volume>| store.listed()[0];
    let oldest = |store: &WebStore<Volume>| store.listed()[3];
    let log = |store: &WebStore<Volume>| store.live();
    for later in [(0, 0), (4, 0), (255, 0), (3, 1), (1, 1)] {
        assert_eq!(named(newest, later), Err(unsupported()), "a run, {later:?}");
        assert_eq!(named(oldest, later), Err(unsupported()), "a run, {later:?}");
    }
    for later in [(0, 0), (4, 12), (2, 13), (2, 0), (1, 12)] {
        assert_eq!(named(log, later), Err(unsupported()), "a log, {later:?}");
    }
    let damaged = |refused| matches!(refused, Err(Refusal::CannotRecover(_)));
    assert!(damaged(named(newest, (2, 12))), "a log's header on a run");
    assert!(
        damaged(named(newest, (1, 0))),
        "a manifest's header on a run"
    );
    assert!(damaged(named(log, (3, 0))), "a run's header on a log");
    assert!(damaged(named(log, (1, 0))), "a manifest's header on a log");
}

/// A numbered file no manifest names is debris whatever it holds, and its header is not
/// read: under format 1 every live file is named by the newest manifest.
#[test]
fn an_unnamed_file_under_a_header_this_build_does_not_write_is_debris() {
    for later in LATER {
        let (volume, store) = layered(4, 20, Options::default(), Defect::None);
        let listed = store.listed();
        drop(store);
        let free = volume.bytes.borrow().keys().max().unwrap() + 1;
        let mut unnamed = volume.bytes.borrow()[&listed[0]].clone();
        head(&mut unnamed, later, true);
        volume.bytes.borrow_mut().insert(free, unnamed);
        let before = volume.bytes.borrow().clone();
        let store = WebDirectory::new(volume.clone())
            .open(Path::new(DIR), 1)
            .unwrap();
        assert_eq!(store.listed(), listed, "{later:?}");
        assert!(store.finished().contains(&free), "{later:?}");
        let held = volume.bytes.borrow();
        assert!(listed.iter().all(|run| held[run] == before[run]));
    }
}

type Bytes = BTreeMap<FileNumber, Vec<u8>>;

/// A store whose manifest names the most this build writes, with a flush under way: its
/// four runs, newest first, then its frozen log and its live log.
fn six() -> (Volume, [FileNumber; 6]) {
    let (volume, mut store) = layered(4, 20, Options::default(), Defect::None);
    let row = Operation::Put(b"later".to_vec(), b"row".to_vec());
    let batch = Batch::new([row]).unwrap();
    store.commit(&batch, Durability::Strict).unwrap();
    assert!(store.choose_job(Chosen::Flush(1)));
    assert_eq!(store.maintain(), Ok(true));
    let frozen = store.state.frozen.expect("the freeze names two logs");
    let mut named = store.listed();
    named.extend([frozen, store.live()]);
    (volume, named.try_into().unwrap())
}

#[derive(Debug, Eq, PartialEq)]
enum Destroy {
    /// Refused, with every file's bytes as they were.
    Refused(Refusal),
    /// The empty manifest is published, every numbered file is handed back and the next
    /// open reads no row.
    Cleared,
}

const GONE: &str = "a destroy went ahead over a named file this build does not read";

/// A destroy over the store of `six` once `edit` has changed the named file at `at`.
fn destroy(
    at: usize,
    edit: impl FnOnce(&mut Bytes, FileNumber),
    defect: Defect,
) -> Result<Destroy, String> {
    let (volume, named) = six();
    edit(&mut volume.bytes.borrow_mut(), named[at]);
    let before = volume.bytes.borrow().clone();
    let mut directory = WebDirectory::new(volume.clone());
    directory.defect = defect;
    let requests = match directory.destroy_checked(Path::new(DIR)) {
        Ok(requests) => requests,
        Err(refusal) if *volume.bytes.borrow() == before => return Ok(Destroy::Refused(refusal)),
        Err(refusal) => return Err(format!("a destroy refused as {refusal} changed a file")),
    };
    let kept = |file: &&FileNumber| **file > 1 && !requests.finished().contains(file);
    if let Some(file) = before.keys().find(kept) {
        return Err(format!("a destroy that went ahead kept file {file}"));
    }
    volume.serve(&requests);
    let store = directory.open(Path::new(DIR), 2).map_err(|refusal| {
        format!("after a destroy that went ahead the open answered {refusal}")
    })?;
    let mut rows = 0;
    store.range(ALL, &mut |_, _| (rows += 1, true).1).unwrap();
    if rows != 0 || !store.listed().is_empty() {
        return Err(format!("a destroyed store reads {rows} rows"));
    }
    Ok(Destroy::Cleared)
}

/// The destroy is refused as a format this build does not read, by its number.
fn refuses(at: usize, later: (u8, u8), version: u8, defect: Defect) -> Result<(), String> {
    let edit = |files: &mut Bytes, file: FileNumber| {
        let bytes = files.get_mut(&file).unwrap();
        bytes[8] = version;
        head(bytes, later, true);
    };
    let version = u32::from(version);
    match destroy(at, edit, defect)? {
        Destroy::Refused(Refusal::UnsupportedFormat { version: refused }) if refused == version => {
            Ok(())
        }
        Destroy::Refused(refusal) => Err(format!("a destroy answered {refusal}")),
        Destroy::Cleared => Err(GONE.into()),
    }
}

/// A destroy reads the header of each run and log the manifest names, as an open does:
/// a later build's file is live, and a destroy that read none would hand it back.
#[test]
fn a_named_file_under_a_header_this_build_does_not_write_refuses_the_destroy() {
    let mut refused = 0;
    for at in 0..6 {
        let laters = match at {
            0..4 => [(0, 0), (4, 0), (255, 0), (3, 1), (1, 1)],
            _ => [(0, 0), (4, 12), (2, 13), (2, 0), (1, 12)],
        };
        for later in laters {
            let named = format!("named file {at}, {later:?}");
            assert_eq!(refuses(at, later, 1, Defect::None), Ok(()), "{named}");
            refused += 1;
        }
        // A format other than 1 is refused by its number, whatever else the header says.
        let kind = if at < 4 { (3, 0) } else { (2, 12) };
        for version in [0, 2] {
            assert_eq!(refuses(at, kind, version, Defect::None), Ok(()), "{at}");
            refused += 1;
        }
    }
    println!("named files of a later build: {refused} destroys refused over four runs, a frozen log and a live log, with every file unchanged");
}

/// Only a header under a checksum that holds, in a format this build does not read,
/// stops a destroy. A named file that is missing, shorter than a header, not a byte
/// store's, under a damaged header or under another kind this build writes is a broken
/// store, which a destroy clears.
#[test]
fn a_named_file_that_is_missing_short_or_damaged_does_not_stop_a_destroy() {
    type Edit = Box<dyn Fn(&mut Bytes, FileNumber)>;
    let cut = |length: usize| -> Edit {
        Box::new(move |files, file| files.get_mut(&file).unwrap().truncate(length))
    };
    let set = |later: (u8, u8), sealed: bool| -> Edit {
        Box::new(move |files, file| head(files.get_mut(&file).unwrap(), later, sealed))
    };
    let mut cleared = 0;
    for at in [0, 3, 4, 5] {
        let mut edits: Vec<(&str, Edit)> = vec![
            ("missing", Box::new(|files, file| drop(files.remove(&file)))),
            ("empty", cut(0)),
            ("of 8 bytes", cut(8)),
            ("of 15 bytes", cut(15)),
            (
                "of another magic",
                Box::new(|files, file| files.get_mut(&file).unwrap()[0] ^= 1),
            ),
            ("a manifest's header", set((1, 0), true)),
            (
                "another kind's header",
                set(if at < 4 { (2, 12) } else { (3, 0) }, true),
            ),
        ];
        edits.extend(LATER.map(|later| ("under a wrong checksum", set(later, false))));
        for (named, edit) in edits {
            let destroyed = destroy(at, edit, Defect::None);
            assert_eq!(destroyed, Ok(Destroy::Cleared), "named file {at} {named}");
            cleared += 1;
        }
    }
    println!("broken named files: {cleared} destroys cleared the store");
}

/// The cost of a destroy: both slots, 16 bytes of each named file, one write and one flush.
fn destroy_calls(defect: Defect) -> (u64, u64, u64, u64, u64) {
    let (volume, _) = six();
    let before = volume.counts.get();
    let mut directory = WebDirectory::new(volume.clone());
    directory.defect = defect;
    directory.destroy_checked(Path::new(DIR)).unwrap();
    let after = volume.counts.get();
    (
        after.reads - before.reads,
        after.read_bytes - before.read_bytes,
        after.lengths - before.lengths,
        after.writes - before.writes,
        after.flushes - before.flushes,
    )
}

#[test]
fn a_destroy_reads_sixteen_bytes_of_each_named_file() {
    let slots = 2 * manifest::MAX_BYTES as u64;
    assert_eq!(destroy_calls(Defect::None), (8, slots + 6 * 16, 2, 1, 1));
    assert_eq!(
        destroy_calls(Defect::DestroyReadsNoNamedFile),
        (2, slots, 2, 1, 1)
    );
}

#[test]
fn seeded_destroy_that_reads_no_named_file_is_refused() {
    let seed = Defect::DestroyReadsNoNamedFile;
    // A log of kind 2 with a tear unit of 13, and a run of kind 4.
    for (at, later) in [(5, (2, 13)), (4, (2, 13)), (0, (4, 0)), (3, (4, 0))] {
        let refused = refuses(at, later, 1, seed).unwrap_err();
        println!(
            "a destroy that reads no named file, over named file {at} as {later:?}: {refused}"
        );
        assert_eq!(refused, GONE);
    }
}

/// A manifest that reserves its first log names none, and the open reads the reserved
/// log's header: so does the destroy.
#[test]
fn a_reserved_log_under_a_header_this_build_does_not_write_refuses_the_destroy() {
    for defect in [Defect::None, Defect::DestroyReadsNoNamedFile] {
        let volume = Volume::new();
        drop(WebDirectory::new(volume.clone()).open(Path::new(DIR), 1));
        let latest = || manifest::latest(&mut volume.clone(), Defect::None).unwrap();
        let (selected, _) = latest().unwrap();
        volume.bytes.borrow_mut().insert(selected, Vec::new());
        let (_, state) = latest().unwrap();
        assert!(state.log.is_none() && !state.destroyed());
        let log = state.next - 1;
        head(
            volume.bytes.borrow_mut().get_mut(&log).unwrap(),
            (2, 13),
            true,
        );
        let before = volume.bytes.borrow().clone();
        let mut directory = WebDirectory::new(volume.clone());
        directory.defect = defect;
        assert_eq!(directory.open(Path::new(DIR), 1).err(), Some(unsupported()));
        let destroyed = directory.destroy_checked(Path::new(DIR)).map(drop);
        match defect {
            Defect::None => assert_eq!(destroyed, Err(unsupported())),
            _ => assert_eq!(destroyed, Ok(())),
        }
        assert!(*volume.bytes.borrow() == before || defect != Defect::None);
    }
}
