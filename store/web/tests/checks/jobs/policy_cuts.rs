//! The joins the policy itself chooses, cut at their slices (LLP 1172.026.004 §5). No
//! job here is chosen through the hook. Commits arrive back to back, so each flush goes
//! ahead of the join that is due at three runs of the newest level, and the join the
//! policy then begins takes four of them, or five in a full list. Every call of the
//! join is crashed before each of its file calls and after it: the calls that take a
//! slice as well as the two that publish. A slice's bytes are one write that no flush
//! has covered, so the images hold it whole, lost, and torn at a sector. In a third
//! history two flushes publish above the join of four, the second taking the first's
//! run with it from a full list, and the join's slices behind them are cut the same
//! way. Each image is opened, read by range, by get and by the independent reader, and
//! settled.
use super::*;

/// A newest level under which the source's oldest run, of 24 rows, is of the next
/// level and every run above it is of the newest.
const LEVEL: u64 = 4_096;

/// What a call did, of the calls from the one that begins the join.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Cut {
    /// A slice of the join with no run published above it since it began.
    Slice,
    /// A slice of the join behind a flush that published above it.
    Moved,
    /// The flush of the join's output, or its manifest.
    Publication,
    /// The join's first call, a call of a flush above it, or files handed back.
    Other,
}

const EVERY: [Cut; 4] = [Cut::Slice, Cut::Moved, Cut::Publication, Cut::Other];

#[derive(Debug, Default)]
struct Found {
    /// The join the policy began, and each place it had in the list after.
    places: Vec<(usize, usize)>,
    /// The images verified, by the kind of call they cut, in the order of `EVERY`.
    images: [usize; 4],
    /// The calls that wrote a slice of the join's output, and the images that hold part
    /// of such a slice's one write and not all of it: with no run published above the
    /// join, and behind a flush that published above it.
    slices: [usize; 2],
    torn: [usize; 2],
    listed: usize,
    took: usize,
}

/// The source's three runs under `LEVEL`, then `before` flushes, each from a commit
/// that arrives before the call that would begin the join, then the join the policy
/// chooses, of the 2 + `before` leading runs. With `above`, commits behind the join's
/// first slice freeze at once and their flushes go ahead of it; without, one commit
/// stays in the log beside it. `defect` is the engine from the call that begins the
/// join, and the calls whose kind is in `cut` are crashed.
fn joined(
    (before, above): (usize, bool),
    defect: Defect,
    search: (usize, usize),
    cut: &[Cut],
) -> Result<Found, (Cut, What)> {
    let (image, mut rows) = source(0);
    let disk = Files::from_image(image);
    let mut driver = directory(TestHost::with_disk(disk.clone()), Defect::None);
    driver.inner.options.slice_bytes = 600;
    driver.inner.options.level_bytes = LEVEL;
    // Any record owes a freeze, so a commit's flush is begun by the next call.
    driver.inner.options.freeze_bytes = 0;
    let mut store = driver.open(Path::new(DIR), 1).unwrap();
    let levels = |store: &WebStore<CountedFiles>| -> Vec<u8> {
        store.runs.iter().map(|run| store.level(run)).collect()
    };
    assert_eq!(levels(&store), [0, 0, 1]);
    // Deletes of keys the oldest run holds and of one a newer run holds, beside puts.
    let first = [
        vec![delete(10), delete(15), put(1, 6, 300)],
        vec![delete(8), put(33, 5, 300)],
        vec![delete(5), delete(31), put(7, 4, 40), put(32, 4, 300)],
    ];
    for edits in first.into_iter().take(before) {
        commit(&mut store, &mut rows, edits);
        // The flush, its publication and the files it hands back: the commit after it
        // arrives before the call that would begin the join.
        loop {
            serve(&disk, &store, true);
            store.maintain().unwrap();
            if store.rewrite.is_none() && store.retired.is_none() {
                break;
            }
        }
        assert!(store.merge.is_none() && store.log.record_bytes == 0);
    }
    serve(&disk, &store, true);
    let small = 2 + before;
    // The join is the policy's: no job was chosen, and this is the merge it owes.
    assert!(!store.chosen && store.plan.is_none() && store.merge.is_none());
    assert_eq!(levels(&store)[..small], vec![0; small]);
    assert_eq!(store.runs.len(), small + 1);
    let due = store.merge_job().map(|job| (job.from, job.to));
    assert_eq!(due, Some((0, small)));
    store.defect = defect;
    if !above {
        store.options.freeze_bytes = u64::MAX;
    }
    // A delete of a key the join's inputs put and of one the oldest run holds, and then
    // that key put again above its delete.
    let mut later = vec![
        vec![delete(13), put(11, 8, 40), put(36, 8, 300)],
        vec![delete(11), delete(33), put(35, 7, 300)],
    ];
    later.drain(..usize::from(!above));
    let mut lists = vec![store.listed()];
    let (mut checked, mut found) = (BTreeSet::new(), Found::default());
    loop {
        serve(&disk, &store, false);
        let quiet = store.rewrite.is_none() && store.retired.is_none();
        let sliced = store.merge.as_ref().is_some_and(|join| join.offset > 0);
        if quiet && sliced {
            if let Some(edits) = later.pop() {
                commit(&mut store, &mut rows, edits);
            }
        }
        let join = store
            .merge
            .as_ref()
            .map(|join| (join.file, join.offset as usize, join.ready().is_some()));
        // A freeze that has a place in the list goes ahead of the join's slice.
        let freezes = store.freeze_due() && store.place().is_some();
        let kind = match join {
            Some((_, _, true)) if quiet => Cut::Publication,
            Some(_) if quiet && !freezes && found.places.len() > 1 => Cut::Moved,
            Some(_) if quiet && !freezes => Cut::Slice,
            _ => Cut::Other,
        };
        driver.host.trace.replace(Some(Vec::new()));
        let more = store.maintain().map_err(|_| (kind, What::Settle))?;
        let mut cuts = driver.host.trace.take().unwrap();
        cuts.push(disk.crash());
        if !lists.contains(&store.listed()) {
            lists.push(store.listed());
        }
        found.listed = found.listed.max(store.runs.len());
        if let Some(flush) = &store.rewrite {
            found.took = found.took.max(flush.job.to);
        }
        let place = store.merge.as_ref().map(|join| join.job);
        if let Some(place) = place.map(|job| (job.from, job.to)) {
            if found.places.last() != Some(&place) {
                found.places.push(place);
            }
        }
        // What the slice wrote: the join's output from `from` to its end.
        let slice = matches!(kind, Cut::Slice | Cut::Moved);
        let wrote = join.filter(|_| slice).map(|(file, from, _)| {
            let length = disk.clone().len(file).unwrap() as usize;
            let mut whole = vec![0; length];
            disk.clone().read(file, 0, &mut whole).unwrap();
            (file, from, whole)
        });
        // A slice that fills no block takes its input and writes nothing.
        let wrote = wrote.filter(|(_, from, whole)| whole.len() > *from);
        let behind = usize::from(kind == Cut::Moved);
        found.slices[behind] += usize::from(wrote.is_some());
        for crash in cuts.into_iter().filter(|_| cut.contains(&kind)) {
            for image in crash.states(17, search.0, search.1).images.into_keys() {
                if !checked.insert((image.clone(), rows.clone())) {
                    continue;
                }
                verify(&image, &rows, &lists, defect).map_err(|what| (kind, what))?;
                found.images[EVERY.iter().position(|&every| every == kind).unwrap()] += 1;
                let torn = wrote.as_ref().is_some_and(|(file, from, whole)| {
                    let held = image.get(file).map_or(&[][..], |bytes| &bytes[..]);
                    held.len() > *from && held[*from..] != whole[*from..]
                });
                found.torn[behind] += usize::from(torn);
            }
        }
        serve(&disk, &store, true);
        if !more {
            break;
        }
    }
    assert!(later.is_empty() && store.rewrite.is_none() && store.merge.is_none());
    Ok(found)
}

/// Two flushes and the join of four, three and the join of five in a full list, and the
/// join of four with two flushes published above it.
const FOUR: (usize, bool) = (2, false);
const FIVE: (usize, bool) = (3, false);
const ABOVE: (usize, bool) = (2, true);

/// The join of four the policy chooses takes its slices and publishes with a commit in
/// the log beside it: every image of a cut slice and of the publication recovers the
/// accepted rows, the images of a torn slice among them.
#[test]
#[ignore = "hourly: the policy's join of four at its slice cuts, at the small search"]
fn the_policys_join_of_four_recovers_at_its_slice_cuts() {
    let cut = [Cut::Slice, Cut::Publication];
    let four = joined(FOUR, Defect::None, (4, 1), &cut).unwrap();
    println!("the policy's join of four: {four:?}");
    assert_eq!(four.places, [(0, 4)]);
    let [slices, _, publications, _] = four.images;
    assert!(four.slices[0] >= 5 && slices >= 40 && publications >= 12 && four.torn[0] >= 8);
}

/// The joins of four and of five at every call, with a wider search, and the slices of
/// the join of four behind two flushes published above it: the first moves the join one
/// run down, and the second takes the first's run with it and leaves the join's place.
#[test]
#[ignore = "hourly: every cut of the policy's joins of four and of five"]
fn hourly_the_policys_joins_of_four_and_of_five_recover_at_every_cut() {
    let began = std::time::Instant::now();
    for (history, runs) in [(FOUR, 4), (FIVE, 5)] {
        let found = joined(history, Defect::None, (96, 16), &EVERY).unwrap();
        println!("the policy's join of {runs}: {found:?}");
        assert_eq!(found.places, [(0, runs)]);
        assert_eq!(found.listed, runs + 1);
        let [slices, _, publications, _] = found.images;
        assert!(found.slices[0] >= 5 && slices >= 200 && publications >= 60);
        assert!(found.torn[0] >= 40, "{found:?}");
    }
    let above = joined(ABOVE, Defect::None, (96, 16), &EVERY).unwrap();
    println!("two flushes above the policy's join of four: {above:?}");
    assert_eq!(above.places, [(0, 4), (1, 5)]);
    assert!(above.listed == 6 && above.took == 1);
    let [_, moved, publications, other] = above.images;
    assert!(
        moved >= 100 && publications >= 60 && other >= 400,
        "{above:?}"
    );
    assert!(above.slices[1] >= 3 && above.torn[1] >= 10, "{above:?}");
    println!("the policy's joins: {:?}", began.elapsed());
}

/// A writer that drops the deletes it meets is refused at the publication of the join
/// of four and of five, and so is a job that hands its inputs back once its last slice
/// is written, at the first cut of the publication. Behind two flushes above the join
/// of four: where the flushes are the writer that drops its deletes, an image of a
/// slice of the join cut behind them shows a deleted key; a join that asks past the run
/// behind it once a flush has published above it loses a delete at its publication;
/// and a join moved one run down behind the flush that took a run publishes over runs
/// that are not its inputs.
#[test]
#[ignore = "hourly: the seeds of the policy's joins of four and of five"]
fn seeded_policy_joins_are_refused_at_their_cuts() {
    let refused = |history, seed, cut: &[Cut]| {
        let found = joined(history, seed, (12, 3), cut).map(|found| found.images);
        println!("{seed:?} in {history:?}: {found:?}");
        found.map(drop)
    };
    for history in [FOUR, FIVE] {
        let lost = refused(history, Defect::MergeDropsDelete, &EVERY);
        assert_eq!(lost, Err((Cut::Publication, What::Range)));
        let early = refused(history, Defect::EarlyReclaim, &EVERY);
        assert_eq!(early, Err((Cut::Publication, What::Open)));
    }
    let shown = refused(ABOVE, Defect::MergeDropsDelete, &[Cut::Moved]);
    assert_eq!(shown, Err((Cut::Moved, What::Range)));
    let asked = refused(ABOVE, Defect::AsksAMovedPlaceTwice, &EVERY);
    assert_eq!(asked, Err((Cut::Publication, What::Range)));
    let moved = refused(ABOVE, Defect::ShiftsByOne, &EVERY);
    assert_eq!(moved, Err((Cut::Publication, What::Open)));
}
