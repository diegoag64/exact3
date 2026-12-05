use exact_store_faults::{NativeCut, NativeOp};
use std::path::{Path, PathBuf};

fn pending(writes: usize) -> NativeCut {
    let mut cut = NativeCut::default();
    cut.existing(PathBuf::from("/s/log"), 1, Vec::new());
    for i in 0..writes {
        cut.step(&NativeOp::Write(1, i * 4096, vec![i as u8 + 1]));
    }
    cut
}

#[test]
fn images_say_when_a_search_was_sampled() {
    let few = pending(2);
    let mut images = 0;
    few.images(Path::new("/s"), |_| images += 1);
    assert!(images >= 4);
    assert_eq!(few.sampled(), 0);

    // The search enumerates the orders of at most 32 pending writes.
    let many = pending(33);
    many.images(Path::new("/s"), |_| {});
    assert!(many.sampled() > 0);
}

/// Whether every image of `cut` holds the directory `/s/p`.
fn keeps(cut: &NativeCut) -> bool {
    let mut kept = true;
    cut.images(Path::new("/s"), |image| kept &= image.contains_key("p/"));
    kept
}

/// An entry a failed sync of its directory left cached is written by a later sync of that
/// directory only once a change names it (LLP 1172.026.004.002.001 §5): after a name made
/// beside it a cut can lose it, and after it is moved away and back no cut does.
#[test]
fn a_failed_syncs_entry_is_written_only_after_a_change_names_it() {
    let stuck = || {
        let mut cut = NativeCut::default();
        cut.step(&NativeOp::Mkdir("/s/p".into()));
        cut.lose_directory(Path::new("/s"));
        cut
    };
    let mut beside = stuck();
    beside.step(&NativeOp::Create(2, "/s/marker".into()));
    beside.step(&NativeOp::Directory("/s".into()));
    assert!(!keeps(&beside), "a change beside the entry wrote it");
    let mut moved = stuck();
    moved.step(&NativeOp::Rename(1, "/s/p".into(), "/s/p.stage".into()));
    moved.step(&NativeOp::Rename(1, "/s/p.stage".into(), "/s/p".into()));
    moved.step(&NativeOp::Directory("/s".into()));
    assert!(
        keeps(&moved),
        "moving the entry away and back did not write it"
    );
}
