//! A flush published above a join in flight (LLP 1172.026.004 §5), cut at each
//! publication. The join of the source's newest runs begins and takes a slice. The
//! policy's flushes then go ahead of it, each from a commit behind the publication of
//! the one before, and each publication moves the join's place with its inputs: one run
//! down where the flush had a place in the list, and one run up where the flush took
//! the two leading runs of a full list with it. Each call that publishes the last flush
//! or, behind it, the join is crashed before each of its file calls and after it, and
//! each image is opened, read by range, by get and by the independent reader, and
//! settled.
use super::*;

#[derive(Debug, Default, PartialEq)]
struct Above {
    images: usize,
    /// The places the join had in the list, the most runs listed, and the most runs a
    /// flush took with it.
    places: Vec<(usize, usize)>,
    listed: usize,
    took: usize,
}

/// The join of the `join` newest runs over `extra` runs above the source's three, with
/// `flushes` flushes ahead of it.
fn above(
    (extra, join, flushes): (u32, usize, usize),
    defect: Defect,
    search: (usize, usize),
) -> Result<Above, Finding> {
    let (image, mut rows) = source(extra);
    let disk = Files::from_image(image);
    let mut driver = directory(TestHost::with_disk(disk.clone()), defect);
    driver.inner.options.slice_bytes = 600;
    let mut store = driver.open(Path::new(DIR), 1).unwrap();
    assert!(store.choose_job(Chosen::Join(join)));
    // Deletes of keys the oldest run holds and of one a newer run holds, beside puts.
    let mut edits = vec![
        vec![delete(10), delete(15), put(1, 6, 300)],
        vec![delete(8), put(33, 5, 300)],
        vec![delete(5), delete(31), put(7, 4, 40), put(32, 4, 300)],
    ];
    edits.truncate(flushes);
    let mut lists = vec![store.listed()];
    let (mut checked, mut found) = (BTreeSet::new(), Above::default());
    loop {
        serve(&disk, &store, false);
        let sliced = store.merge.as_ref().is_some_and(|join| join.offset > 0);
        if sliced && store.rewrite.is_none() && store.retired.is_none() {
            if let Some(edits) = edits.pop() {
                commit(&mut store, &mut rows, edits);
                store.options.freeze_bytes = 0;
            }
        }
        let ready = |job: &Option<crate::maintenance::Rewrite>| {
            job.as_ref().is_some_and(|job| job.ready().is_some())
        };
        let publishes = edits.is_empty() && (ready(&store.rewrite) || ready(&store.merge));
        let phase = [Phase::Rewrite, Phase::Publish][usize::from(publishes)];
        driver.host.trace.replace(Some(Vec::new()));
        let more = store.maintain().map_err(|_| (phase, What::Settle))?;
        let mut cuts = driver.host.trace.take().unwrap();
        cuts.push(disk.crash());
        if !lists.contains(&store.listed()) {
            lists.push(store.listed());
        }
        found.listed = found.listed.max(store.runs.len());
        if let Some(flush) = &store.rewrite {
            found.took = found.took.max(flush.job.to);
        }
        if let Some(place) = store
            .merge
            .as_ref()
            .map(|join| (join.job.from, join.job.to))
        {
            if found.places.last() != Some(&place) {
                found.places.push(place);
            }
        }
        for crash in cuts.into_iter().filter(|_| publishes) {
            for image in crash.states(17, search.0, search.1).images.into_keys() {
                if checked.insert((image.clone(), rows.clone())) {
                    verify(&image, &rows, &lists, defect).map_err(|what| (phase, what))?;
                }
            }
        }
        serve(&disk, &store, true);
        if !more {
            break;
        }
    }
    assert!(edits.is_empty() && store.rewrite.is_none() && store.merge.is_none());
    found.images = checked.len();
    Ok(found)
}

/// Four runs, the join of the two newest, and three flushes: the third finds the list
/// full and takes the two runs above the join.
const TWO_ABOVE: (u32, usize, usize) = (1, 2, 3);
/// Five runs, the join of the three newest, and one flush, whose run is the sixth.
const SIXTH: (u32, usize, usize) = (2, 3, 1);
const SMALL: (usize, usize) = (4, 1);

/// A flush that takes two runs above a join moves the join one run up the list, and a
/// flush that publishes a sixth run above a join moves it one run down: every image of
/// each publication recovers the accepted rows.
#[test]
fn a_flush_published_above_a_join_moves_it_with_its_inputs_at_every_cut() {
    let began = std::time::Instant::now();
    let two = above(TWO_ABOVE, Defect::None, SMALL).unwrap();
    println!("a flush of two runs above a join: {two:?}");
    assert_eq!(two.places, [(0, 2), (1, 3), (2, 4), (1, 3)]);
    assert!(two.listed == 6 && two.took == 2 && two.images >= 30);
    let sixth = above(SIXTH, Defect::None, SMALL).unwrap();
    println!("a sixth run above a join: {sixth:?}");
    assert_eq!(sixth.places, [(0, 3), (1, 4)]);
    assert!(sixth.listed == 6 && sixth.took == 0 && sixth.images >= 30);
    println!("both cuts: {:?}", began.elapsed());
}

/// An engine that moves the join one run down whatever the flush took leaves it past
/// its inputs behind the flush of two runs, and a writer that drops the deletes it
/// meets shows a deleted key again once its flush is published above the join.
#[test]
fn seeded_moved_place_and_lost_delete_above_a_join_are_refused() {
    let moved = above(TWO_ABOVE, Defect::ShiftsByOne, SMALL);
    println!("a join moved one run down behind a flush of two: {moved:?}");
    assert_eq!(moved.map(drop), Err((Phase::Publish, What::Open)));
    for cut in [TWO_ABOVE, SIXTH] {
        let lost = above(cut, Defect::MergeDropsDelete, SMALL).map(drop);
        assert_eq!(lost, Err((Phase::Publish, What::Range)), "{cut:?}");
    }
}
