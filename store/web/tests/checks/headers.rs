//! LLP 1172.026.004.000 §4, rule 4: under the magic and a header checksum that holds,
//! format 1 with a kind or a byte 11 this build does not write is a format this build does
//! not read. A crash cannot write that header, since a changed byte fails the checksum;
//! a later build can. In a slot it refuses an open, a read of the manifests, a destroy and
//! a writer's check, whatever the other slot holds, and no file changes. In a file the
//! manifest names it refuses the open. A numbered file no manifest names is debris.
use super::churn::Volume;
use super::jobs::layered;
use super::reserved::{
    refuses_destroy, refuses_open, stated, torn, unsupported, Beside, Stated, DESTROY, DESTROYED,
    NO_MANIFEST, PLACES, ROLLED_BACK,
};
use super::*;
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
