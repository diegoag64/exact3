//! A delete that no older run can hold is not written (LLP 1172.026.004 §5), and one an
//! older run holds is: the arrival a writer that asks the wrong runs does not survive.
//!
//! Key 24 is held by the oldest of the source's three runs alone, in its last block. It
//! is deleted, and keys 25 and 26, its neighbours in that block's bracket, which no run
//! holds, are put above it and deleted. A flush writes the three deletes as a run on top,
//! a merge takes that run with the next, and a merge again, so that the delete of 24
//! comes to lie directly above the oldest run. Every maintenance call is crashed before
//! each of its file calls and after it, and each image is opened, read by range, by get
//! and by the independent reader, and settled.
use super::*;

/// Answers the images verified, and the deletes the jobs met with a run behind their
/// output, those they did not write and the runs they asked.
fn arrive(defect: Defect, search: (usize, usize)) -> Result<(usize, [u64; 3]), Finding> {
    let (image, mut rows) = source(0);
    let disk = Files::from_image(image);
    let mut driver = directory(TestHost::with_disk(disk.clone()), defect);
    driver.inner.options.slice_bytes = 1_200;
    let mut store = driver.open(Path::new(DIR), 1).unwrap();
    let above = vec![delete(24), put(25, 4, 40), put(26, 4, 40)];
    commit(&mut store, &mut rows, above);
    let deleted = vec![delete(25), delete(26), put(34, 4, 300)];
    commit(&mut store, &mut rows, deleted);
    let mut lists = vec![store.listed()];
    let mut checked = BTreeSet::new();
    for chosen in [Chosen::Flush(0), Chosen::Newest, Chosen::Newest] {
        assert!(store.choose_job(chosen), "{chosen:?}");
        loop {
            serve(&disk, &store, false);
            let phase = match store.rewrite.as_ref().or(store.merge.as_ref()) {
                _ if store.retired.is_some() => Phase::Reclaim,
                Some(job) if job.ready().is_some() => Phase::Publish,
                Some(_) => Phase::Rewrite,
                None => Phase::Start,
            };
            driver.host.trace.replace(Some(Vec::new()));
            let more = store.maintain().unwrap();
            let mut cuts = driver.host.trace.take().unwrap();
            cuts.push(disk.crash());
            if !lists.contains(&store.listed()) {
                lists.push(store.listed());
            }
            for crash in cuts {
                for image in crash.states(17, search.0, search.1).images.into_keys() {
                    if checked.insert(image.clone()) {
                        verify(&image, &rows, &lists, defect).map_err(|what| (phase, what))?;
                    }
                }
            }
            serve(&disk, &store, true);
            if !more {
                break;
            }
        }
    }
    assert_eq!(store.listed().len(), 2);
    Ok((checked.len(), store.spared))
}

/// The crash images of each cut that a build verifies, and hourly: histories and samples.
const SMALL: (usize, usize) = (4, 1);
const WHOLE: (usize, usize) = (12, 3);

/// The flush meets three deletes over three runs and writes the one the oldest run
/// holds; each merge meets the deletes of its inputs again.
fn written(search: (usize, usize), floor: usize) {
    let (images, spared) = arrive(Defect::None, search).unwrap();
    println!(
        "a delete beside deletes no run holds: {images} crash images; the jobs met {} deletes \
         over older runs, did not write {} and asked {} runs",
        spared[0], spared[1], spared[2]
    );
    assert!(images >= floor, "{images} images");
    assert_eq!(spared[1], 2, "{spared:?}");
}

#[test]
fn a_delete_an_older_run_holds_is_written_and_one_no_run_holds_is_not() {
    written(SMALL, 60);
}

/// The seeds, each a deleted row returned on the image a crash at a publication leaves:
/// a writer that asks no run; one that asks the runs behind the run behind its output,
/// which loses the delete where it lies directly above the run that holds its key; and a
/// merge that takes the place of the older runs wrongly once a flush has published above
/// it, which a flush ahead of the merge of the two newest runs refuses.
fn seeded(search: (usize, usize)) {
    let found = |defect| arrive(defect, search).map(drop);
    let lost = Err((Phase::Publish, What::Range));
    assert_eq!(found(Defect::MergeDropsDelete), lost);
    assert_eq!(found(Defect::AsksPastTheRunBehind), lost);
    let pair = |defect| explore_pair((0, Chosen::Newest), 1, defect, false, search).map(drop);
    assert_eq!(pair(Defect::AsksAMovedPlaceTwice), lost);
}

#[test]
fn seeded_writers_that_ask_the_wrong_runs_return_a_deleted_row() {
    seeded(SMALL);
}

/// The whole search of each cut, and what the arrival does not refuse. A merge that moves
/// its place twice is sound until a flush publishes above it, and every delete the
/// arrival keeps is of a key the oldest run holds, so it passes a writer that asks that
/// run alone.
#[test]
#[ignore = "hourly: the whole search of each cut, and the arrivals that pass a seeded writer"]
fn hourly_a_delete_an_older_run_holds_at_every_image_of_each_cut() {
    written(WHOLE, 250);
    seeded(WHOLE);
    let found = |defect| arrive(defect, WHOLE).map(drop);
    assert_eq!(found(Defect::AsksAMovedPlaceTwice), Ok(()));
    assert_eq!(found(Defect::AsksTheOldestAlone), Ok(()));
    let pair = explore_pair((0, Chosen::Newest), 1, Defect::None, false, WHOLE).map(drop);
    assert_eq!(pair, Ok(()));
}

/// Key 31 is held by the newest of the source's three runs alone. Its delete is flushed
/// as a run on top, so the run that holds it is the one directly behind the output, with
/// two older runs behind that. Answers what a get of the key returns behind the flush.
fn middle(defect: Defect) -> Option<Vec<u8>> {
    let (image, mut rows) = source(0);
    let disk = Files::from_image(image);
    let driver = directory(TestHost::with_disk(disk.clone()), defect);
    let mut store = driver.open(Path::new(DIR), 1).unwrap();
    commit(&mut store, &mut rows, vec![delete(31)]);
    assert!(store.choose_job(Chosen::Flush(0)));
    settle(&disk, &mut store).unwrap();
    assert_eq!(
        store.spared[0], 1,
        "the flush met the delete over older runs"
    );
    store.get(&key_bytes(31)).unwrap()
}

/// A writer that asks the oldest run behind its output and none between does not write
/// the delete of a key a middle run holds, and a get returns the put.
#[test]
fn seeded_writer_that_asks_the_oldest_run_alone_returns_a_row_a_middle_run_holds() {
    assert_eq!(middle(Defect::None), None);
    let returned = middle(Defect::AsksTheOldestAlone);
    println!(
        "a writer that asks the oldest run alone: a get of the deleted key returns {} bytes",
        returned.as_ref().map_or(0, Vec::len)
    );
    assert_eq!(returned, Some(vec![3; 300]));
}
